use crate::error::{AppError, AppResult};
use crate::services::docker::{
    container_summary_state_string, extract_compose_info, matches_filter,
};
use bollard::models::{
    ContainerCreateBody, ContainerInspectResponse, ContainerSummary, EndpointSettings,
    NetworkingConfig,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, CreateImageOptionsBuilder, InspectContainerOptions,
    InspectImageOptions, ListContainersOptionsBuilder, RemoveContainerOptionsBuilder,
    StopContainerOptionsBuilder,
};
use bollard::Docker;
use futures::StreamExt;
use reqwest::header::{ACCEPT, AUTHORIZATION, USER_AGENT};
use reqwest::Client;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    UpToDate,
    Available,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContainerUpdateInfo {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub compose_project: Option<String>,
    pub compose_service: Option<String>,
    pub current_digest: Option<String>,
    pub remote_digest: Option<String>,
    pub status: UpdateStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DockerUpdatesResponse {
    pub updates: Vec<ContainerUpdateInfo>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateContainerResult {
    pub container_id: String,
    pub name: String,
}

struct CachedRemoteDigest {
    digest: Option<String>,
    fetched_at: Instant,
}

struct CachedUpdatesList {
    response: DockerUpdatesResponse,
    fetched_at: Instant,
}

pub struct DockerUpdatesService {
    client: Client,
    digest_cache: Arc<RwLock<HashMap<String, CachedRemoteDigest>>>,
    list_cache: Arc<RwLock<HashMap<String, CachedUpdatesList>>>,
}

impl DockerUpdatesService {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent("GopDash/0.1 (docker-updates)")
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_default(),
            digest_cache: Arc::new(RwLock::new(HashMap::new())),
            list_cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn cache_key(filter_names: &[String], show_all: bool) -> String {
        let mut names = filter_names.to_vec();
        names.sort();
        format!("{}:{show_all}", names.join(","))
    }

    pub async fn get_updates(
        &self,
        docker: &Docker,
        filter_names: &[String],
        show_all: bool,
        force: bool,
        ttl_secs: u64,
    ) -> AppResult<DockerUpdatesResponse> {
        let key = Self::cache_key(filter_names, show_all);

        if !force {
            let cache = self.list_cache.read().await;
            if let Some(cached) = cache.get(&key) {
                if cached.fetched_at.elapsed().as_secs() < ttl_secs {
                    return Ok(cached.response.clone());
                }
            }
        }

        let updates = self
            .fetch_updates(docker, filter_names, show_all, force, ttl_secs)
            .await?;
        let response = DockerUpdatesResponse {
            updates,
            checked_at: chrono::Utc::now().to_rfc3339(),
        };

        self.list_cache.write().await.insert(
            key,
            CachedUpdatesList {
                response: response.clone(),
                fetched_at: Instant::now(),
            },
        );

        Ok(response)
    }

    pub async fn invalidate_list_cache(&self) {
        self.list_cache.write().await.clear();
    }

    pub async fn invalidate_digest_cache(&self) {
        self.digest_cache.write().await.clear();
    }

    async fn fetch_updates(
        &self,
        docker: &Docker,
        filter_names: &[String],
        show_all: bool,
        force: bool,
        digest_ttl_secs: u64,
    ) -> AppResult<Vec<ContainerUpdateInfo>> {
        let options = Some(
            ListContainersOptionsBuilder::default()
                .all(show_all)
                .build(),
        );

        let containers = docker
            .list_containers(options)
            .await
            .map_err(|e| AppError::Docker(e.to_string()))?;

        let mut result = Vec::new();
        for summary in containers {
            let Some(info) = self
                .inspect_update_info(
                    docker,
                    summary,
                    filter_names,
                    show_all,
                    digest_ttl_secs,
                    force,
                )
                .await?
            else {
                continue;
            };
            result.push(info);
        }

        result.sort_by(|a, b| a.name.cmp(&b.name));
        result.retain(|item| item.status == UpdateStatus::Available);
        Ok(result)
    }

    pub async fn update_container(&self, docker: &Docker, id: &str) -> AppResult<UpdateContainerResult> {
        let inspect = docker
            .inspect_container(id, None::<InspectContainerOptions>)
            .await
            .map_err(|e| AppError::Docker(format!("Inspect failed: {e}")))?;

        let name = inspect
            .name
            .as_deref()
            .map(|n| n.trim_start_matches('/').to_string())
            .ok_or_else(|| AppError::Docker("Container name missing".into()))?;

        let image = inspect
            .config
            .as_ref()
            .and_then(|c| c.image.clone())
            .ok_or_else(|| AppError::Docker("Container image missing".into()))?;

        pull_image(docker, &image).await?;

        let was_running = inspect
            .state
            .as_ref()
            .and_then(|s| s.running)
            .unwrap_or(false);

        if was_running {
            docker
                .stop_container(
                    id,
                    Some(StopContainerOptionsBuilder::default().t(30).build()),
                )
                .await
                .map_err(|e| AppError::Docker(format!("Stop failed: {e}")))?;
        }

        docker
            .remove_container(
                id,
                Some(RemoveContainerOptionsBuilder::default().force(true).build()),
            )
            .await
            .map_err(|e| AppError::Docker(format!("Remove failed: {e}")))?;

        let create_config = build_create_config(&inspect, &image)?;
        let mut create_options = CreateContainerOptionsBuilder::default().name(&name);
        if let Some(platform) = inspect.platform.as_deref() {
            if !platform.is_empty() {
                create_options = create_options.platform(platform);
            }
        }

        let created = docker
            .create_container(Some(create_options.build()), create_config)
            .await
            .map_err(|e| AppError::Docker(format!("Recreate failed: {e}")))?;

        if was_running {
            docker
                .start_container(&created.id, None)
                .await
                .map_err(|e| AppError::Docker(format!("Start failed: {e}")))?;
        }

        self.invalidate_digest_cache().await;
        self.invalidate_list_cache().await;

        // Laisse Docker finaliser l'image avant la prochaine comparaison de digests.
        tokio::time::sleep(Duration::from_millis(750)).await;

        Ok(UpdateContainerResult {
            container_id: created.id,
            name,
        })
    }

    async fn inspect_update_info(
        &self,
        docker: &Docker,
        summary: ContainerSummary,
        filter_names: &[String],
        show_all: bool,
        digest_ttl_secs: u64,
        force: bool,
    ) -> AppResult<Option<ContainerUpdateInfo>> {
        let id = summary.id.unwrap_or_default();
        let name = summary
            .names
            .as_ref()
            .and_then(|n| n.first())
            .map(|n| n.trim_start_matches('/').to_string())
            .unwrap_or_default();

        let (compose_project, compose_service) =
            extract_compose_info(&summary.labels, &name);

        if !filter_names.is_empty() && !show_all {
            if !matches_filter(
                &name,
                compose_project.as_deref(),
                filter_names,
            ) {
                return Ok(None);
            }
        }

        let inspect = docker
            .inspect_container(&id, None::<InspectContainerOptions>)
            .await
            .map_err(|e| AppError::Docker(e.to_string()))?;

        let image = inspect
            .config
            .as_ref()
            .and_then(|c| c.image.clone())
            .unwrap_or_else(|| summary.image.unwrap_or_default());

        let state = container_summary_state_string(summary.state);

        if image.contains('@') {
            return Ok(Some(ContainerUpdateInfo {
                id,
                name,
                image,
                state,
                compose_project,
                compose_service,
                current_digest: None,
                remote_digest: None,
                status: UpdateStatus::Unknown,
                error: Some("Image pinned by digest".into()),
            }));
        }

        let local_digests = local_digests_for_container(docker, &inspect, &image).await;
        let current_digest = local_digests.first().cloned();
        let (remote_digest, error) = self
            .remote_digest(&image, digest_ttl_secs, force)
            .await;
        let status = resolve_update_status(
            &self.client,
            &image,
            &local_digests,
            remote_digest.as_ref(),
            error.as_ref(),
        )
        .await;

        Ok(Some(ContainerUpdateInfo {
            id,
            name,
            image,
            state,
            compose_project,
            compose_service,
            current_digest,
            remote_digest,
            status,
            error,
        }))
    }

    async fn remote_digest(
        &self,
        image: &str,
        ttl_secs: u64,
        force: bool,
    ) -> (Option<String>, Option<String>) {
        let Some(parsed) = parse_image_reference(image) else {
            return (None, Some("Unsupported image reference".into()));
        };

        if !force {
            if let Some(cached) = self.digest_cache.read().await.get(image) {
                if cached.fetched_at.elapsed().as_secs() < ttl_secs {
                    return (cached.digest.clone(), None);
                }
            }
        }

        let result = fetch_remote_digest(&self.client, &parsed).await;
        let (digest, error) = match result {
            Ok(d) => (d, None),
            Err(e) => (None, Some(e)),
        };

        if digest.is_some() {
            self.digest_cache.write().await.insert(
                image.to_string(),
                CachedRemoteDigest {
                    digest: digest.clone(),
                    fetched_at: Instant::now(),
                },
            );
        }

        (digest, error)
    }
}

impl Default for DockerUpdatesService {
    fn default() -> Self {
        Self::new()
    }
}

struct ParsedImage {
    registry: String,
    repository: String,
    tag: String,
}

fn parse_image_reference(image: &str) -> Option<ParsedImage> {
    let image = image.split('@').next()?.trim();
    if image.is_empty() {
        return None;
    }

    let mut registry = "registry-1.docker.io".to_string();
    let mut remainder = image;

    if let Some(idx) = image.find('/') {
        let head = &image[..idx];
        if head.contains('.') || head.contains(':') || head == "localhost" {
            registry = match head {
                "docker.io" => "registry-1.docker.io".into(),
                other => other.into(),
            };
            remainder = &image[idx + 1..];
        }
    }

    let (repository, tag) = match remainder.rsplit_once(':') {
        Some((repo, tag)) if !tag.contains('/') => (repo.to_string(), tag.to_string()),
        _ => (remainder.to_string(), "latest".to_string()),
    };

    let repository = if registry == "registry-1.docker.io" && !repository.contains('/') {
        format!("library/{repository}")
    } else {
        repository
    };

    Some(ParsedImage {
        registry,
        repository,
        tag,
    })
}

async fn local_digests(docker: &Docker, image: &str) -> Vec<String> {
    let Some(inspected) = docker
        .inspect_image(image, None::<InspectImageOptions>)
        .await
        .ok()
    else {
        return Vec::new();
    };

    repo_digests_from_inspect(&inspected)
}

async fn local_digests_for_container(
    docker: &Docker,
    inspect: &ContainerInspectResponse,
    image_ref: &str,
) -> Vec<String> {
    if let Some(image_id) = inspect.image.as_deref() {
        if let Ok(inspected) = docker
            .inspect_image(image_id, None::<InspectImageOptions>)
            .await
        {
            let digests = repo_digests_from_inspect(&inspected);
            if !digests.is_empty() {
                return digests;
            }
        }
    }

    local_digests(docker, image_ref).await
}

fn repo_digests_from_inspect(inspected: &bollard::models::ImageInspect) -> Vec<String> {
    let mut digests: Vec<String> = inspected
        .repo_digests
        .as_ref()
        .map(|items| items.iter().map(|d| normalize_digest(d)).collect())
        .unwrap_or_default();

    digests.sort();
    digests.dedup();
    digests
}

async fn resolve_update_status(
    client: &Client,
    image: &str,
    local_digests: &[String],
    remote_digest: Option<&String>,
    fetch_error: Option<&String>,
) -> UpdateStatus {
    if local_digests.is_empty() || remote_digest.is_none() {
        return UpdateStatus::Unknown;
    }

    let remote = remote_digest.unwrap();
    if local_digests.iter().any(|local| local == remote) {
        return UpdateStatus::UpToDate;
    }

    let Some(parsed) = parse_image_reference(image) else {
        return UpdateStatus::Unknown;
    };

    match fetch_platform_digest(client, &parsed).await {
        Ok(Some(platform)) if local_digests.iter().any(|local| local == &platform) => {
            UpdateStatus::UpToDate
        }
        Ok(Some(_)) | Ok(None) => UpdateStatus::Available,
        Err(_) if fetch_error.is_some() => UpdateStatus::Unknown,
        Err(_) => UpdateStatus::Available,
    }
}

const MANIFEST_ACCEPT: &str = "application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json";

const SINGLE_MANIFEST_ACCEPT: &str =
    "application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json";

async fn fetch_platform_digest(client: &Client, parsed: &ParsedImage) -> Result<Option<String>, String> {
    let token = fetch_registry_token(client, parsed).await.ok();
    let response = fetch_manifest(client, parsed, token.as_deref(), MANIFEST_ACCEPT).await?;

    let response = if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        let challenge = response
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| "Registry HTTP 401 Unauthorized".to_string())?;
        let new_token = token_from_www_authenticate(client, challenge).await?;
        let retry = fetch_manifest(client, parsed, Some(&new_token), MANIFEST_ACCEPT).await?;
        if !retry.status().is_success() {
            return Err(format!("Registry HTTP {}", retry.status()));
        }
        retry
    } else {
        if !response.status().is_success() {
            return Err(format!("Registry HTTP {}", response.status()));
        }
        response
    };

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if !content_type.contains("manifest.list")
        && !content_type.contains("image.index")
        && !content_type.contains("index.v1")
    {
        return tag_manifest_digest(&response);
    }

    let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    let child_digest = pick_platform_digest(&body)
        .ok_or_else(|| "No platform manifest in registry index".to_string())?;

    let child_url = format!(
        "https://{}/v2/{}/manifests/{}",
        parsed.registry,
        parsed.repository,
        digest_reference(&child_digest)
    );
    let mut request = client
        .get(&child_url)
        .header(ACCEPT, SINGLE_MANIFEST_ACCEPT);
    if let Some(token) = token.as_deref() {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    let child_response = request.send().await.map_err(|e| e.to_string())?;
    if !child_response.status().is_success() {
        return Err(format!("Registry HTTP {}", child_response.status()));
    }
    tag_manifest_digest(&child_response)
}

fn pick_platform_digest(body: &serde_json::Value) -> Option<String> {
    let manifests = body.get("manifests")?.as_array()?;

    let preferred = [
        ("linux", "amd64"),
        ("linux", "arm64"),
        ("linux", "arm"),
    ];

    for (os, arch) in preferred {
        if let Some(entry) = manifests.iter().find(|m| {
            m.get("platform")
                .and_then(|p| {
                    Some((
                        p.get("os")?.as_str()?,
                        p.get("architecture")?.as_str()?,
                    ))
                })
                .is_some_and(|(p_os, p_arch)| p_os == os && p_arch == arch)
        }) {
            if let Some(digest) = entry.get("digest").and_then(|d| d.as_str()) {
                return Some(normalize_digest(digest));
            }
        }
    }

    manifests
        .first()
        .and_then(|m| m.get("digest"))
        .and_then(|d| d.as_str())
        .map(|d| normalize_digest(d))
}

fn digest_reference(normalized: &str) -> String {
    if normalized.contains(':') {
        normalized.to_string()
    } else {
        format!("sha256:{normalized}")
    }
}


async fn fetch_remote_digest(client: &Client, parsed: &ParsedImage) -> Result<Option<String>, String> {
    let token = fetch_registry_token(client, parsed).await.ok();
    let response = fetch_manifest(client, parsed, token.as_deref(), MANIFEST_ACCEPT).await?;

    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        if let Some(challenge) = response
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
        {
            if let Ok(new_token) = token_from_www_authenticate(client, challenge).await {
                let retry =
                    fetch_manifest(client, parsed, Some(&new_token), MANIFEST_ACCEPT).await?;
                if !retry.status().is_success() {
                    return Err(format!("Registry HTTP {}", retry.status()));
                }
                return tag_manifest_digest(&retry);
            }
        }
        return Err("Registry HTTP 401 Unauthorized".into());
    }

    if !response.status().is_success() {
        return Err(format!("Registry HTTP {}", response.status()));
    }

    tag_manifest_digest(&response)
}

async fn fetch_manifest(
    client: &Client,
    parsed: &ParsedImage,
    token: Option<&str>,
    accept: &str,
) -> Result<reqwest::Response, String> {
    let manifest_url = format!(
        "https://{}/v2/{}/manifests/{}",
        parsed.registry, parsed.repository, parsed.tag
    );

    let mut request = client.get(&manifest_url).header(ACCEPT, accept);
    if let Some(token) = token {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }

    request.send().await.map_err(|e| e.to_string())
}

fn tag_manifest_digest(response: &reqwest::Response) -> Result<Option<String>, String> {
    Ok(response
        .headers()
        .get("docker-content-digest")
        .and_then(|v| v.to_str().ok())
        .map(|d| normalize_digest(d)))
}

async fn token_from_www_authenticate(client: &Client, header: &str) -> Result<String, String> {
    let params = parse_bearer_challenge(header)?;
    let realm = params
        .get("realm")
        .ok_or_else(|| "Missing realm in WWW-Authenticate".to_string())?;

    let mut url = reqwest::Url::parse(realm).map_err(|e| e.to_string())?;
    {
        let mut pairs = url.query_pairs_mut();
        if let Some(service) = params.get("service") {
            pairs.append_pair("service", service);
        }
        if let Some(scope) = params.get("scope") {
            pairs.append_pair("scope", scope);
        }
    }

    let response = client
        .get(url)
        .header(USER_AGENT, "GopDash/0.1")
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !response.status().is_success() {
        return Err(format!("Token HTTP {}", response.status()));
    }

    let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    body.get("token")
        .or_else(|| body.get("access_token"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "Missing token in auth response".into())
}

fn parse_bearer_challenge(header: &str) -> Result<std::collections::HashMap<String, String>, String> {
    let header = header.trim();
    let rest = header
        .strip_prefix("Bearer ")
        .ok_or_else(|| "Unsupported auth challenge".to_string())?;

    let mut params = std::collections::HashMap::new();
    for part in rest.split(',') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            let value = value.trim().trim_matches('"');
            params.insert(key.trim().to_string(), value.to_string());
        }
    }

    Ok(params)
}

async fn fetch_registry_token(client: &Client, parsed: &ParsedImage) -> Result<String, String> {
    if parsed.registry == "registry-1.docker.io" {
        let url = format!(
            "https://auth.docker.io/token?service=registry.docker.io&scope=repository:{}:pull",
            parsed.repository
        );
        let response = client
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
        return body
            .get("token")
            .and_then(|t| t.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "Missing registry token".into());
    }

    if parsed.registry == "ghcr.io" {
        let url = format!(
            "https://ghcr.io/token?scope=repository:{}:pull",
            parsed.repository
        );
        let response = client
            .get(url)
            .header(USER_AGENT, "GopDash/0.1")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if response.status().is_success() {
            let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
            if let Some(token) = body.get("token").and_then(|t| t.as_str()) {
                return Ok(token.to_string());
            }
        }
    }

    if parsed.registry == "quay.io" {
        let url = format!(
            "https://quay.io/v2/auth?service=quay.io&scope=repository:{}:pull",
            parsed.repository
        );
        let response = client
            .get(url)
            .header(USER_AGENT, "GopDash/0.1")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if response.status().is_success() {
            let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
            if let Some(token) = body
                .get("token")
                .or_else(|| body.get("access_token"))
                .and_then(|t| t.as_str())
            {
                return Ok(token.to_string());
            }
        }
    }

    Err("No registry token".into())
}

fn normalize_digest(digest: &str) -> String {
    let digest = digest.trim().to_ascii_lowercase();
    if let Some((_, hash)) = digest.split_once("@sha256:") {
        return hash.to_string();
    }
    digest.trim_start_matches("sha256:").to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_digest, parse_bearer_challenge, parse_image_reference, pull_from_image,
        DockerUpdatesService,
    };

    #[test]
    fn cache_key_is_order_independent() {
        assert_eq!(
            DockerUpdatesService::cache_key(&["b".into(), "a".into()], true),
            DockerUpdatesService::cache_key(&["a".into(), "b".into()], true),
        );
    }

    #[test]
    fn normalize_repo_digest() {
        assert_eq!(
            normalize_digest("axllent/mailpit@sha256:ABC123"),
            "abc123"
        );
    }

    #[test]
    fn normalize_image_id() {
        assert_eq!(normalize_digest("sha256:def456"), "def456");
    }

    #[test]
    fn parse_linuxserver_lscr_image() {
        let parsed = parse_image_reference("lscr.io/linuxserver/jackett:latest").unwrap();
        assert_eq!(parsed.registry, "lscr.io");
        assert_eq!(parsed.repository, "linuxserver/jackett");
        assert_eq!(parsed.tag, "latest");
    }

    #[test]
    fn parse_ghcr_image() {
        let parsed = parse_image_reference("ghcr.io/owner/app:1.2").unwrap();
        assert_eq!(parsed.registry, "ghcr.io");
        assert_eq!(parsed.repository, "owner/app");
        assert_eq!(parsed.tag, "1.2");
    }

    #[test]
    fn parse_bearer_auth_header() {
        let params = parse_bearer_challenge(
            r#"Bearer realm="https://auth.example/token",service="registry",scope="repo:pull""#,
        )
        .unwrap();
        assert_eq!(params.get("realm").unwrap(), "https://auth.example/token");
        assert_eq!(params.get("service").unwrap(), "registry");
        assert_eq!(params.get("scope").unwrap(), "repo:pull");
    }

    #[test]
    fn pull_from_image_lscr() {
        let parsed = parse_image_reference("lscr.io/linuxserver/jackett:latest").unwrap();
        assert_eq!(pull_from_image(&parsed), "lscr.io/linuxserver/jackett");
    }

    #[test]
    fn pull_from_image_docker_hub() {
        let parsed = parse_image_reference("linuxserver/jackett:latest").unwrap();
        assert_eq!(pull_from_image(&parsed), "linuxserver/jackett");
    }
}

async fn pull_image(docker: &Docker, image: &str) -> AppResult<()> {
    let pull_ref = image.split('@').next().unwrap_or(image).trim();
    let parsed = parse_image_reference(pull_ref)
        .ok_or_else(|| AppError::Docker(format!("Invalid image reference: {image}")))?;

    let from_image = pull_from_image(&parsed);
    let options = Some(
        CreateImageOptionsBuilder::default()
            .from_image(&from_image)
            .tag(&parsed.tag)
            .build(),
    );

    let mut stream = docker.create_image(options, None, None);
    while let Some(result) = stream.next().await {
        result.map_err(|e| AppError::Docker(format!("Pull failed: {e}")))?;
    }

    Ok(())
}

fn pull_from_image(parsed: &ParsedImage) -> String {
    if parsed.registry == "registry-1.docker.io" {
        if parsed.repository.starts_with("library/") {
            parsed
                .repository
                .trim_start_matches("library/")
                .to_string()
        } else {
            parsed.repository.clone()
        }
    } else {
        format!("{}/{}", parsed.registry, parsed.repository)
    }
}

fn build_create_config(
    inspect: &ContainerInspectResponse,
    image: &str,
) -> AppResult<ContainerCreateBody> {
    let container_config = inspect
        .config
        .as_ref()
        .ok_or_else(|| AppError::Docker("Container config missing".into()))?;

    let json = serde_json::to_value(container_config)
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut create_config: ContainerCreateBody = serde_json::from_value(json)
        .map_err(|e| AppError::Internal(e.into()))?;

    create_config.image = Some(image.to_string());
    create_config.host_config = inspect.host_config.clone();

    if let Some(networks) = inspect
        .network_settings
        .as_ref()
        .and_then(|ns| ns.networks.as_ref())
    {
        if !networks.is_empty() {
            let endpoints: HashMap<String, EndpointSettings> = networks
                .keys()
                .map(|name| (name.clone(), EndpointSettings::default()))
                .collect();
            create_config.networking_config = Some(NetworkingConfig {
                endpoints_config: Some(endpoints),
            });
        }
    }

    Ok(create_config)
}
