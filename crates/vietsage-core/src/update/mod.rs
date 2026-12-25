//! GitHub Release `update.json` version checker and APK auto-update client.

use std::cmp::Ordering;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{CoreError, CoreResult};

/// Default GitHub repository owner for VietSage Android releases.
pub const DEFAULT_GITHUB_OWNER: &str = "ThanhHongA001";

/// Default GitHub repository name for VietSage Android releases.
pub const DEFAULT_GITHUB_REPO: &str = "vietsage_khachsan";

/// Default HTTP `User-Agent` sent when querying GitHub Releases and downloading APKs.
pub const DEFAULT_USER_AGENT: &str = "vietsage_khachsan-auto-updater";

const DEFAULT_CHANGELOG: &str = "Bản cập nhật mới từ GitHub.";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const MIN_REUSABLE_APK_BYTES: u64 = 1024 * 1024;

/// Metadata describing an available application release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// Semantic version string (e.g. `"1.2.3"`).
    pub version_name: String,
    /// Monotonic integer build number (e.g. `101`).
    pub build_number: u64,
    /// Git tag name associated with this release.
    pub tag_name: String,
    /// Direct download URL for the APK artifact.
    pub apk_url: String,
    /// Release changelog text.
    pub changelog: String,
    /// Optional ISO-8601 publication timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
}

impl UpdateInfo {
    /// Formats the version with a leading `v` prefix (e.g. `"v1.2.3"`).
    #[must_use]
    pub fn display_version(&self) -> String {
        format!("v{}", self.version_name)
    }

    /// Parses an [`UpdateInfo`] from a direct `update.json` manifest object.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidInput`] if `value` is not a JSON object.
    pub fn from_manifest_json(value: &Value) -> CoreResult<Self> {
        let Some(obj) = value.as_object() else {
            return Err(CoreError::InvalidInput {
                reason: "update manifest must be a JSON object".to_owned(),
            });
        };

        let build_number = obj.get("buildNumber").map_or(0, parse_json_u64);

        let version_name = obj
            .get("versionName")
            .and_then(Value::as_str)
            .map_or("1.0.0", str::trim)
            .to_owned();

        let default_tag = format!("build-{build_number}");
        let tag_name = obj
            .get("tagName")
            .and_then(Value::as_str)
            .map_or(default_tag, |raw| raw.trim().to_owned());

        let apk_url = obj
            .get("apkUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();

        let changelog = obj
            .get("changelog")
            .and_then(Value::as_str)
            .map_or(DEFAULT_CHANGELOG, str::trim)
            .to_owned();

        let published_at = obj
            .get("publishedAt")
            .and_then(Value::as_str)
            .map(str::to_owned);

        Ok(Self {
            version_name,
            build_number,
            tag_name,
            apk_url,
            changelog,
            published_at,
        })
    }

    /// Parses an [`UpdateInfo`] from a GitHub Releases API JSON payload.
    ///
    /// Returns `None` if `value` is not a JSON object or does not contain an `.apk` asset
    /// with a non-empty `browser_download_url`.
    #[must_use]
    pub fn from_github_release_json(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        let assets = obj.get("assets")?.as_array()?;

        let apk_url = assets.iter().find_map(|asset| {
            let asset_obj = asset.as_object()?;
            let name = asset_obj.get("name")?.as_str()?.to_ascii_lowercase();
            let url = asset_obj.get("browser_download_url")?.as_str()?.trim();
            if name.ends_with(".apk") && !url.is_empty() {
                Some(url.to_owned())
            } else {
                None
            }
        })?;

        let tag_name = obj
            .get("tag_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();

        let (version_name, build_number) = parse_version_from_tag(&tag_name);

        let body = obj
            .get("body")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let changelog = if body.is_empty() {
            DEFAULT_CHANGELOG.to_owned()
        } else {
            body.to_owned()
        };

        let published_at = obj
            .get("published_at")
            .and_then(Value::as_str)
            .map(str::to_owned);

        Some(Self {
            version_name,
            build_number,
            tag_name,
            apk_url,
            changelog,
            published_at,
        })
    }
}

/// Outcome of checking the installed app version against the latest GitHub release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    /// Currently installed semantic version string.
    pub current_version: String,
    /// Currently installed integer build number.
    pub current_build: u64,
    /// Whether a newer release is available for download.
    pub update_available: bool,
    /// Details of the latest remote release, if one was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_update: Option<UpdateInfo>,
}

/// Extracts `(version_name, build_number)` from a GitHub release tag.
///
/// Supports formats such as `v1.0.0-build.101`, `v1.0.0+101`, `1.2.3-45`, `v2.1.0`,
/// and `build-101`.
#[must_use]
pub fn parse_version_from_tag(tag: &str) -> (String, u64) {
    let trimmed = tag.trim();
    let without_v = trimmed.strip_prefix('v').unwrap_or(trimmed);

    let (ver_part, suffix_opt) = match without_v.find(['+', '-']) {
        Some(idx) => (&without_v[..idx], Some(&without_v[idx + 1..])),
        None => (without_v, None),
    };

    if is_three_part_semver(ver_part) {
        match suffix_opt {
            None => return (ver_part.to_owned(), 0),
            Some(suffix) => {
                let digits = suffix
                    .strip_prefix("build.")
                    .or_else(|| suffix.strip_prefix("build"))
                    .unwrap_or(suffix);
                if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                    let build = digits.parse::<u64>().unwrap_or(0);
                    return (ver_part.to_owned(), build);
                }
            }
        }
    }

    let trailing_digits = trimmed
        .rsplit(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap_or_default();
    let build = trailing_digits.parse::<u64>().unwrap_or(0);
    ("1.0.0".to_owned(), build)
}

/// Compares two dot-separated semantic version strings numerically.
#[must_use]
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let mut iter_a = a
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|part| part.trim().parse::<u64>().unwrap_or(0));
    let mut iter_b = b
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|part| part.trim().parse::<u64>().unwrap_or(0));

    loop {
        match (iter_a.next(), iter_b.next()) {
            (None, None) => return Ordering::Equal,
            (va, vb) => {
                let ord = va.unwrap_or(0).cmp(&vb.unwrap_or(0));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Returns `true` when the remote release is strictly newer than the installed build.
///
/// When both `remote_build` and `current_build` are positive and differ, build number
/// comparison takes precedence; otherwise semantic versions are compared.
#[must_use]
pub fn is_remote_newer(
    current_version: &str,
    current_build: u64,
    remote_version: &str,
    remote_build: u64,
) -> bool {
    if remote_build > 0 && current_build > 0 && remote_build != current_build {
        return remote_build > current_build;
    }
    compare_semver(remote_version, current_version) == Ordering::Greater
}

/// HTTP client for checking GitHub Releases (`update.json` + API fallback) and downloading APKs.
#[derive(Debug, Clone)]
pub struct AutoUpdateClient {
    github_owner: String,
    github_repo: String,
    http_client: reqwest::Client,
}

impl AutoUpdateClient {
    /// Creates a client targeting the default VietSage GitHub repository.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Network`] if the underlying HTTP client fails to initialize.
    pub fn new() -> CoreResult<Self> {
        Self::with_repo(DEFAULT_GITHUB_OWNER, DEFAULT_GITHUB_REPO)
    }

    /// Creates a client targeting a custom GitHub `owner/repo`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Network`] if the underlying HTTP client fails to initialize.
    pub fn with_repo(
        github_owner: impl Into<String>,
        github_repo: impl Into<String>,
    ) -> CoreResult<Self> {
        let http_client = reqwest::Client::builder()
            .user_agent(DEFAULT_USER_AGENT)
            .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
            .build()?;
        Ok(Self {
            github_owner: github_owner.into(),
            github_repo: github_repo.into(),
            http_client,
        })
    }

    /// Creates a client with a caller-supplied `reqwest::Client`.
    #[must_use]
    pub fn with_client(
        github_owner: impl Into<String>,
        github_repo: impl Into<String>,
        http_client: reqwest::Client,
    ) -> Self {
        Self {
            github_owner: github_owner.into(),
            github_repo: github_repo.into(),
            http_client,
        }
    }

    /// Returns the GitHub repository web URL.
    #[must_use]
    pub fn repo_url(&self) -> String {
        format!("https://github.com/{}/{}", self.github_owner, self.github_repo)
    }

    /// Returns the direct `update.json` manifest URL for the latest GitHub release.
    #[must_use]
    pub fn manifest_url(&self) -> String {
        format!(
            "https://github.com/{}/{}/releases/latest/download/update.json",
            self.github_owner, self.github_repo
        )
    }

    /// Returns the GitHub Releases API endpoint for the latest release.
    #[must_use]
    pub fn github_api_latest_url(&self) -> String {
        format!(
            "https://api.github.com/repos/{}/{}/releases/latest",
            self.github_owner, self.github_repo
        )
    }

    /// Extracts `(version_name, build_number)` from a GitHub release tag.
    #[must_use]
    pub fn parse_version_from_tag(tag: &str) -> (String, u64) {
        parse_version_from_tag(tag)
    }

    /// Compares two semantic version strings numerically.
    #[must_use]
    pub fn compare_semver(a: &str, b: &str) -> Ordering {
        compare_semver(a, b)
    }

    /// Returns `true` when the remote release is strictly newer than the installed build.
    #[must_use]
    pub fn is_remote_newer(
        current_version: &str,
        current_build: u64,
        remote_version: &str,
        remote_build: u64,
    ) -> bool {
        is_remote_newer(current_version, current_build, remote_version, remote_build)
    }

    /// Fetches the latest [`UpdateInfo`] from `update.json` (with cache-buster), falling back
    /// to the GitHub Releases API if the manifest is unavailable or incomplete.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Network`] on HTTP transport failures or [`CoreError::Json`] if
    /// an HTTP 200 response contains malformed JSON.
    pub async fn fetch_latest_update_info(&self) -> CoreResult<Option<UpdateInfo>> {
        let cache_buster = Utc::now().timestamp_millis();
        let manifest_with_buster = format!("{}?t={cache_buster}", self.manifest_url());

        let manifest_resp = self
            .http_client
            .get(&manifest_with_buster)
            .header(USER_AGENT, DEFAULT_USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;

        if manifest_resp.status().is_success() {
            let maybe_info = manifest_resp
                .json::<Value>()
                .await
                .ok()
                .and_then(|decoded| UpdateInfo::from_manifest_json(&decoded).ok())
                .filter(|info| !info.apk_url.is_empty());
            if let Some(info) = maybe_info {
                return Ok(Some(info));
            }
        }

        let api_resp = self
            .http_client
            .get(self.github_api_latest_url())
            .header(ACCEPT, "application/vnd.github+json")
            .header(USER_AGENT, DEFAULT_USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;

        if api_resp.status().is_success() {
            let decoded: Value = api_resp.json().await?;
            return Ok(UpdateInfo::from_github_release_json(&decoded));
        }

        Ok(None)
    }

    /// Checks whether a newer release is available compared to `current_version` and `current_build`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Network`] or [`CoreError::Json`] if fetching release metadata fails.
    pub async fn check_for_update(
        &self,
        current_version: &str,
        current_build: u64,
    ) -> CoreResult<UpdateCheckResult> {
        let remote = self.fetch_latest_update_info().await?;

        let Some(remote_info) = remote.filter(|info| !info.apk_url.is_empty()) else {
            return Ok(UpdateCheckResult {
                current_version: current_version.to_owned(),
                current_build,
                update_available: false,
                remote_update: None,
            });
        };

        let update_available = is_remote_newer(
            current_version,
            current_build,
            &remote_info.version_name,
            remote_info.build_number,
        );

        Ok(UpdateCheckResult {
            current_version: current_version.to_owned(),
            current_build,
            update_available,
            remote_update: Some(remote_info),
        })
    }

    /// Downloads an APK from `apk_url` into `dest_dir` for `build_number`, reporting progress.
    ///
    /// Reuses an existing cached APK for the same `build_number` when its size matches the
    /// remote `Content-Length` (or exceeds 1 MiB when `Content-Length` is absent), writes to a
    /// temporary `.part` file, and atomically replaces the final `.apk` on completion.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidInput`] if `apk_url` is empty, [`CoreError::Api`] on non-2xx
    /// HTTP responses, [`CoreError::Network`] on transport errors, or [`CoreError::Io`] on
    /// local filesystem errors.
    pub async fn download_apk_to_file<F>(
        &self,
        apk_url: &str,
        dest_dir: impl AsRef<Path>,
        build_number: u64,
        mut on_progress: F,
    ) -> CoreResult<PathBuf>
    where
        F: FnMut(u64, Option<u64>),
    {
        let clean_url = apk_url.trim();
        if clean_url.is_empty() {
            return Err(CoreError::InvalidInput {
                reason: "apk download URL must not be empty".to_owned(),
            });
        }

        let dir = dest_dir.as_ref().to_path_buf();
        let file_name = format!("vietsage_khachsan_build_{build_number}.apk");
        let final_path = dir.join(&file_name);
        let part_path = dir.join(format!("{file_name}.part"));

        let dir_for_prep = dir.clone();
        let final_for_prep = final_path.clone();
        let existing_len = run_blocking_io(move || {
            std::fs::create_dir_all(&dir_for_prep)?;
            cleanup_stale_apks(&dir_for_prep, &final_for_prep);
            match std::fs::metadata(&final_for_prep) {
                Ok(meta) if meta.is_file() => Ok(Some(meta.len())),
                _ => Ok(None),
            }
        })
        .await?;

        let mut response = self
            .http_client
            .get(clean_url)
            .header(USER_AGENT, DEFAULT_USER_AGENT)
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            return Err(CoreError::Api {
                status_code: Some(status.as_u16()),
                error_code: None,
                message: format!("Không thể tải bản cập nhật (HTTP {})", status.as_u16()),
            });
        }

        let total_bytes = response.content_length();

        if let Some(len) = existing_len {
            let size_matches = match total_bytes {
                Some(expected) if expected > 0 => len == expected,
                _ => len > MIN_REUSABLE_APK_BYTES,
            };
            if size_matches {
                on_progress(len, Some(len));
                return Ok(final_path);
            }
            let stale_final = final_path.clone();
            let _ = run_blocking_io(move || {
                let _ = std::fs::remove_file(&stale_final);
                Ok(())
            })
            .await;
        }

        let part_for_create = part_path.clone();
        let mut file_handle = Some(
            run_blocking_io(move || std::fs::File::create(&part_for_create)).await?,
        );

        let mut received_bytes: u64 = 0;
        let stream_result: CoreResult<()> = async {
            while let Some(chunk) = response.chunk().await? {
                let chunk_len = chunk.len() as u64;
                let Some(mut file) = file_handle.take() else {
                    return Err(CoreError::Io(std::io::Error::other(
                        "download file handle unavailable",
                    )));
                };
                let returned_file = run_blocking_io(move || {
                    file.write_all(&chunk)?;
                    Ok(file)
                })
                .await?;
                file_handle = Some(returned_file);
                received_bytes = received_bytes.saturating_add(chunk_len);
                on_progress(received_bytes, total_bytes);
            }

            if let Some(mut file) = file_handle.take() {
                run_blocking_io(move || {
                    file.flush()?;
                    Ok(())
                })
                .await?;
            }
            Ok(())
        }
        .await;

        if let Err(err) = stream_result {
            drop(file_handle);
            let cleanup_part = part_path.clone();
            let _ = run_blocking_io(move || {
                let _ = std::fs::remove_file(&cleanup_part);
                Ok(())
            })
            .await;
            return Err(err);
        }

        let part_for_rename = part_path.clone();
        let final_for_rename = final_path.clone();
        run_blocking_io(move || {
            if final_for_rename.exists() {
                let _ = std::fs::remove_file(&final_for_rename);
            }
            std::fs::rename(&part_for_rename, &final_for_rename)?;
            Ok(())
        })
        .await?;

        Ok(final_path)
    }
}

fn is_three_part_semver(s: &str) -> bool {
    let mut count = 0usize;
    for part in s.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
    count == 3
}

fn parse_json_u64(value: &Value) -> u64 {
    if let Some(num) = value.as_u64() {
        return num;
    }
    if let Some(raw) = value.as_str() {
        return raw.trim().parse::<u64>().unwrap_or(0);
    }
    0
}

fn cleanup_stale_apks(dir: &Path, keep_final: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep_final || !path.is_file() {
            continue;
        }
        let is_apk_or_part = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk") || ext.eq_ignore_ascii_case("part"));
        if is_apk_or_part {
            let _ = std::fs::remove_file(&path);
        }
    }
}

async fn run_blocking_io<T, F>(f: F) -> CoreResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> std::io::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|err| CoreError::Io(std::io::Error::other(err.to_string())))?
        .map_err(CoreError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_version_from_tag_supports_standard_and_fallback_formats() {
        assert_eq!(
            parse_version_from_tag("v1.0.0-build.101"),
            ("1.0.0".to_owned(), 101)
        );
        assert_eq!(
            parse_version_from_tag("v1.2.3+45"),
            ("1.2.3".to_owned(), 45)
        );
        assert_eq!(
            parse_version_from_tag("2.4.1-build77"),
            ("2.4.1".to_owned(), 77)
        );
        assert_eq!(
            parse_version_from_tag("v3.0.0"),
            ("3.0.0".to_owned(), 0)
        );
        assert_eq!(
            parse_version_from_tag("build-205"),
            ("1.0.0".to_owned(), 205)
        );
        assert_eq!(
            parse_version_from_tag("release-latest"),
            ("1.0.0".to_owned(), 0)
        );
    }

    #[test]
    fn compare_semver_orders_versions_numerically() {
        assert_eq!(compare_semver("1.0.0", "1.0.0"), Ordering::Equal);
        assert_eq!(compare_semver("1.2.0", "1.10.0"), Ordering::Less);
        assert_eq!(compare_semver("1.10.0", "1.2.9"), Ordering::Greater);
        assert_eq!(compare_semver("2.0", "2.0.0"), Ordering::Equal);
        assert_eq!(compare_semver("v1.2.4", "1.2.3"), Ordering::Greater);
    }

    #[test]
    fn is_remote_newer_prioritizes_positive_build_numbers_then_semver() {
        assert!(is_remote_newer("1.0.0", 100, "1.0.0", 101));
        assert!(!is_remote_newer("1.0.0", 101, "1.0.0", 101));
        assert!(!is_remote_newer("1.0.0", 102, "2.0.0", 101));

        // Same build or missing build falls back to semver.
        assert!(is_remote_newer("1.0.0", 100, "1.0.1", 100));
        assert!(is_remote_newer("1.0.0", 0, "1.1.0", 0));
        assert!(!is_remote_newer("1.2.0", 0, "1.1.9", 0));
    }

    #[test]
    fn update_info_from_manifest_json_handles_int_and_string_build_number() {
        let payload = json!({
            "versionName": " 1.4.2 ",
            "buildNumber": "142",
            "tagName": " v1.4.2-build.142 ",
            "apkUrl": " https://example.com/app.apk ",
            "changelog": " Sửa lỗi ổn định ",
            "publishedAt": "2026-12-20T10:00:00Z"
        });

        let parsed = UpdateInfo::from_manifest_json(&payload);
        let Ok(info) = parsed else {
            panic!("expected valid UpdateInfo");
        };
        assert_eq!(info.version_name, "1.4.2");
        assert_eq!(info.build_number, 142);
        assert_eq!(info.tag_name, "v1.4.2-build.142");
        assert_eq!(info.apk_url, "https://example.com/app.apk");
        assert_eq!(info.changelog, "Sửa lỗi ổn định");
        assert_eq!(info.published_at.as_deref(), Some("2026-12-20T10:00:00Z"));
        assert_eq!(info.display_version(), "v1.4.2");

        let int_payload = json!({
            "buildNumber": 88,
            "apkUrl": "https://example.com/v88.apk"
        });
        let Ok(info2) = UpdateInfo::from_manifest_json(&int_payload) else {
            panic!("expected valid UpdateInfo with defaults");
        };
        assert_eq!(info2.version_name, "1.0.0");
        assert_eq!(info2.build_number, 88);
        assert_eq!(info2.tag_name, "build-88");
        assert_eq!(info2.changelog, DEFAULT_CHANGELOG);

        assert!(matches!(
            UpdateInfo::from_manifest_json(&json!(["not-an-object"])),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn update_info_from_github_release_json_selects_apk_asset() {
        let release = json!({
            "tag_name": "v1.5.0-build.150",
            "body": "Cải tiến tốc độ quét CCCD",
            "published_at": "2026-12-21T08:30:00Z",
            "assets": [
                {
                    "name": "update.json",
                    "browser_download_url": "https://example.com/update.json"
                },
                {
                    "name": "vietsage-release.APK",
                    "browser_download_url": "https://example.com/vietsage-release.APK"
                }
            ]
        });

        let Some(info) = UpdateInfo::from_github_release_json(&release) else {
            panic!("expected Some(UpdateInfo)");
        };
        assert_eq!(info.version_name, "1.5.0");
        assert_eq!(info.build_number, 150);
        assert_eq!(info.tag_name, "v1.5.0-build.150");
        assert_eq!(info.apk_url, "https://example.com/vietsage-release.APK");
        assert_eq!(info.changelog, "Cải tiến tốc độ quét CCCD");
        assert_eq!(info.published_at.as_deref(), Some("2026-12-21T08:30:00Z"));

        let no_apk = json!({
            "tag_name": "v1.5.0",
            "assets": [
                {
                    "name": "checksums.txt",
                    "browser_download_url": "https://example.com/checksums.txt"
                }
            ]
        });
        assert!(UpdateInfo::from_github_release_json(&no_apk).is_none());
    }

    #[test]
    fn client_urls_match_configured_owner_and_repo() {
        let Ok(client) = AutoUpdateClient::with_repo("acme", "mobile") else {
            panic!("expected client creation to succeed");
        };
        assert_eq!(client.repo_url(), "https://github.com/acme/mobile");
        assert_eq!(
            client.manifest_url(),
            "https://github.com/acme/mobile/releases/latest/download/update.json"
        );
        assert_eq!(
            client.github_api_latest_url(),
            "https://api.github.com/repos/acme/mobile/releases/latest"
        );
    }
}
