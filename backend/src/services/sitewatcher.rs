use crate::config::SiteWatcherConfig;
use crate::error::{AppError, AppResult};
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

const SPARKLINE_MAX_BARS: usize = 36;

#[derive(Debug, Clone, Serialize)]
pub struct SiteWatcherStatus {
    pub days: u32,
    pub domain_count: usize,
    pub healthy_count: usize,
    pub attention_count: usize,
    pub down_count: usize,
    pub success_percent: Option<f64>,
    pub last_checked_at: Option<String>,
    pub domains: Vec<SiteWatcherDomain>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SiteWatcherDomain {
    pub domain: String,
    /// Normalized: healthy | attention | down | unknown
    pub state: String,
    pub attention_count: u32,
    pub success_percent: Option<f64>,
    pub latency_ms: Option<f64>,
    pub last_checked_at: Option<String>,
    /// 0 = empty/unknown, 1 = ok, 2 = fail, 3 = mixed
    pub sparkline: Vec<u8>,
}

struct CachedStatus {
    raw: Value,
    fetched_at: Instant,
    cache_key: String,
}

pub struct SiteWatcherService {
    client: Client,
    insecure_client: Client,
    cache: Arc<RwLock<Option<CachedStatus>>>,
}

impl SiteWatcherService {
    pub fn new() -> Self {
        let client = Client::builder()
            .user_agent("GopDash/0.1 (sitewatcher)")
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();

        let insecure_client = Client::builder()
            .user_agent("GopDash/0.1 (sitewatcher)")
            .timeout(Duration::from_secs(20))
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap_or_default();

        Self {
            client,
            insecure_client,
            cache: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn get_status(
        &self,
        cfg: &SiteWatcherConfig,
        days: u32,
        compact: bool,
        domain_filter: &[String],
        cache_secs: u64,
        force: bool,
    ) -> AppResult<SiteWatcherStatus> {
        let days = normalize_days(days);
        let url = build_data_url(&cfg.url, days)?;
        let cache_key = format!("{url}|{}", cfg.bearer_token.as_deref().unwrap_or(""));

        let needs_fetch = force || {
            let cache = self.cache.read().await;
            cache.as_ref().is_none_or(|c| {
                c.cache_key != cache_key || c.fetched_at.elapsed().as_secs() >= cache_secs
            })
        };

        if needs_fetch {
            let raw = self.fetch_json(cfg, &url).await?;
            *self.cache.write().await = Some(CachedStatus {
                raw,
                fetched_at: Instant::now(),
                cache_key,
            });
        }

        let cache = self.cache.read().await;
        let raw = cache
            .as_ref()
            .map(|c| &c.raw)
            .ok_or_else(|| AppError::Internal(anyhow::anyhow!("SiteWatcher cache empty")))?;

        Ok(parse_status(raw, days, compact, domain_filter))
    }

    async fn fetch_json(&self, cfg: &SiteWatcherConfig, url: &str) -> AppResult<Value> {
        let client = if cfg.insecure {
            &self.insecure_client
        } else {
            &self.client
        };

        let mut req = client.get(url).header("Accept", "application/json");
        if let Some(token) = cfg.bearer_token.as_ref().map(|t| t.trim()).filter(|t| !t.is_empty())
        {
            req = req.bearer_auth(token);
        }

        let response = req
            .send()
            .await
            .map_err(|e| AppError::BadRequest(format!("SiteWatcher request failed: {e}")))?;

        if !response.status().is_success() {
            return Err(AppError::BadRequest(format!(
                "SiteWatcher returned HTTP {}",
                response.status()
            )));
        }

        response
            .json::<Value>()
            .await
            .map_err(|e| AppError::BadRequest(format!("Invalid SiteWatcher JSON: {e}")))
    }
}

fn normalize_days(days: u32) -> u32 {
    match days {
        7 => 7,
        30 => 30,
        _ => 1,
    }
}

fn build_data_url(configured: &str, days: u32) -> AppResult<String> {
    let base = configured.trim();
    if base.is_empty() {
        return Err(AppError::BadRequest("SiteWatcher URL is empty".into()));
    }

    let without_query = base.split('?').next().unwrap_or(base).trim_end_matches('/');
    // Accept either ".../gopdash/data" or ".../gopdash" (append /data).
    let data_url = if without_query.ends_with("/data") {
        without_query.to_string()
    } else {
        format!("{without_query}/data")
    };

    Ok(format!("{data_url}?days={days}"))
}

fn parse_status(
    raw: &Value,
    days: u32,
    compact: bool,
    domain_filter: &[String],
) -> SiteWatcherStatus {
    let filter: Vec<String> = domain_filter
        .iter()
        .map(|d| d.trim().to_lowercase())
        .filter(|d| !d.is_empty())
        .collect();

    let mut domains = Vec::new();
    if let Some(list) = raw.get("domains").and_then(|v| v.as_array()) {
        for item in list {
            let Some(domain) = string_field(item, &["domain", "name", "host"]) else {
                continue;
            };
            if !filter.is_empty() && !filter.iter().any(|f| domain.to_lowercase().contains(f)) {
                continue;
            }

            let attention_count = number_field(item, &["attention_count"]).unwrap_or(0.0) as u32;
            let current_state = string_field(
                item,
                &["current_state", "state", "status", "latest_availability"],
            )
            .unwrap_or_else(|| "unknown".into());
            let state = normalize_domain_state(&current_state, attention_count);

            let totals = item.get("totals");
            let success_percent = totals
                .and_then(|t| number_field(t, &["success_percent", "uptime_percent"]))
                .or_else(|| number_field(item, &["success_percent", "uptime_percent"]));
            let latency_ms = totals
                .and_then(|t| number_field(t, &["latency_ms", "avg_latency_ms", "response_ms"]))
                .or_else(|| number_field(item, &["latency_ms", "avg_latency_ms"]));
            let last_checked_at = string_field(
                item,
                &[
                    "last_checked_at",
                    "latest_observed_at",
                    "checked_at",
                    "updated_at",
                ],
            );

            let sparkline = if compact {
                Vec::new()
            } else {
                sparkline_from_buckets(item.get("buckets"))
            };

            domains.push(SiteWatcherDomain {
                domain,
                state,
                attention_count,
                success_percent,
                latency_ms,
                last_checked_at,
                sparkline,
            });
        }
    }

    // Problems first, then alphabetical.
    domains.sort_by(|a, b| {
        state_rank(&a.state)
            .cmp(&state_rank(&b.state))
            .then_with(|| a.domain.to_lowercase().cmp(&b.domain.to_lowercase()))
    });

    let domain_count = domains.len();
    let healthy_count = domains.iter().filter(|d| d.state == "healthy").count();
    let attention_count = domains.iter().filter(|d| d.state == "attention").count();
    let down_count = domains.iter().filter(|d| d.state == "down").count();

    let success_percent = raw
        .get("totals")
        .and_then(|t| number_field(t, &["success_percent", "uptime_percent"]))
        .or_else(|| {
            if domain_count == 0 {
                None
            } else {
                let sum: f64 = domains.iter().filter_map(|d| d.success_percent).sum();
                let n = domains.iter().filter(|d| d.success_percent.is_some()).count();
                if n == 0 {
                    None
                } else {
                    Some(sum / n as f64)
                }
            }
        });

    let last_checked_at = domains
        .iter()
        .filter_map(|d| d.last_checked_at.as_ref())
        .max()
        .cloned();

    let response_domains = if compact { Vec::new() } else { domains };

    SiteWatcherStatus {
        days: raw
            .get("days")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .unwrap_or(days),
        domain_count,
        healthy_count,
        attention_count,
        down_count,
        success_percent,
        last_checked_at,
        domains: response_domains,
    }
}

fn normalize_domain_state(raw: &str, attention_count: u32) -> String {
    let s = raw.trim().to_lowercase();
    if matches!(
        s.as_str(),
        "unavailable" | "down" | "critical" | "offline" | "failed" | "fail"
    ) {
        return "down".into();
    }
    if attention_count > 0
        || matches!(
            s.as_str(),
            "warning" | "warn" | "attention" | "degraded" | "slow"
        )
    {
        return "attention".into();
    }
    if matches!(
        s.as_str(),
        "available" | "healthy" | "ok" | "up" | "online" | "success"
    ) {
        return "healthy".into();
    }
    "unknown".into()
}

fn state_rank(state: &str) -> u8 {
    match state {
        "down" => 0,
        "attention" => 1,
        "unknown" => 2,
        _ => 3,
    }
}

fn sparkline_from_buckets(buckets: Option<&Value>) -> Vec<u8> {
    let Some(arr) = buckets.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    if arr.is_empty() {
        return Vec::new();
    }

    let step = ((arr.len() as f64) / SPARKLINE_MAX_BARS as f64)
        .ceil()
        .max(1.0) as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < arr.len() {
        let end = (i + step).min(arr.len());
        let slice = &arr[i..end];
        let mut ok = 0u64;
        let mut fail = 0u64;
        let mut samples = 0u64;
        for b in slice {
            ok += number_field(b, &["successful", "success", "ok"]).unwrap_or(0.0) as u64;
            fail += number_field(b, &["failed", "fail", "errors"]).unwrap_or(0.0) as u64;
            samples += number_field(b, &["sample_count", "samples", "count"]).unwrap_or(0.0) as u64;
        }
        let bar = if samples == 0 && ok == 0 && fail == 0 {
            0
        } else if fail == 0 {
            1
        } else if ok == 0 {
            2
        } else {
            3
        };
        out.push(bar);
        i = end;
    }
    out
}

fn string_field(obj: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(s) = v.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

fn number_field(obj: &Value, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_f64() {
                return Some(n);
            }
            if let Some(n) = v.as_i64() {
                return Some(n as f64);
            }
            if let Some(s) = v.as_str() {
                if let Ok(n) = s.parse::<f64>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_data_url_variants() {
        assert_eq!(
            build_data_url("http://192.168.1.200:8084/gopdash/data", 1).unwrap(),
            "http://192.168.1.200:8084/gopdash/data?days=1"
        );
        assert_eq!(
            build_data_url("http://192.168.1.200:8084/gopdash", 7).unwrap(),
            "http://192.168.1.200:8084/gopdash/data?days=7"
        );
        assert_eq!(
            build_data_url("http://host/status?x=1", 30).unwrap(),
            "http://host/status/data?days=30"
        );
    }

    #[test]
    fn parses_compact_and_detailed() {
        let raw = json!({
            "days": 1,
            "totals": { "success_percent": 99.5 },
            "domains": [
                {
                    "domain": "b.example",
                    "current_state": "available",
                    "attention_count": 0,
                    "last_checked_at": "2026-12-10T12:00:00Z",
                    "totals": { "success_percent": 100.0, "latency_ms": 50.0 },
                    "buckets": [
                        { "successful": 2, "failed": 0, "sample_count": 2 },
                        { "successful": 1, "failed": 1, "sample_count": 2 }
                    ]
                },
                {
                    "domain": "a.example",
                    "current_state": "unavailable",
                    "attention_count": 0,
                    "totals": { "success_percent": 80.0, "latency_ms": 200.0 }
                }
            ]
        });

        let compact = parse_status(&raw, 1, true, &[]);
        assert_eq!(compact.domain_count, 2);
        assert_eq!(compact.down_count, 1);
        assert_eq!(compact.healthy_count, 1);
        assert!(compact.domains.is_empty());
        assert_eq!(compact.success_percent, Some(99.5));

        let detailed = parse_status(&raw, 1, false, &[]);
        assert_eq!(detailed.domains.len(), 2);
        assert_eq!(detailed.domains[0].domain, "a.example");
        assert_eq!(detailed.domains[0].state, "down");
        assert_eq!(detailed.domains[1].sparkline, vec![1, 3]);
    }
}
