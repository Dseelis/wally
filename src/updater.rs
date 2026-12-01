use std::{
    env, fs,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use reqwest::{Client, StatusCode};
use semver::Version;
use serde::Deserialize;
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;

const API_URL: &str = "https://api.github.com/repos/Dseelis/wally/releases/latest";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

pub async fn update() -> Result<()> {
    println!("Checking GitHub for updates (installed version {CURRENT_VERSION})...");

    let client = Client::builder()
        .user_agent(concat!("wally/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .build()
        .context("Failed to create HTTP client")?;

    let response = client
        .get(API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("Failed to check GitHub for updates")?;

    if response.status() == StatusCode::NOT_FOUND {
        println!("No stable release found on GitHub.");
        return Ok(());
    }

    let release: GitHubRelease = response
        .error_for_status()
        .context("GitHub release request failed")?
        .json()
        .await
        .context("Failed to read GitHub release metadata")?;

    let current = parse_version(CURRENT_VERSION)?;
    let latest = parse_version(&release.tag_name)?;
    if !latest.cmp_precedence(&current).is_gt() {
        println!(
            "No update available. Latest stable release is {}.",
            release.tag_name
        );
        return Ok(());
    }

    println!("New version available: {}", release.tag_name);
    let asset_name = platform_asset_name()?;
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == asset_name)
        .with_context(|| format!("GitHub release {} has no {asset_name} asset", release.tag_name))?;

    let executable = env::current_exe().context("Failed to locate the Wally executable")?;
    let install_dir = executable
        .parent()
        .context("Failed to locate the Wally install directory")?;
    let mut staged = NamedTempFile::new_in(install_dir)
        .with_context(|| format!("Cannot stage an update in {}", install_dir.display()))?;

    let workspace = tempfile::tempdir().context("Failed to create an update directory")?;
    let archive = workspace.path().join(asset_name);
    let extracted = workspace.path().join("extracted");
    fs::create_dir(&extracted).context("Failed to create an extraction directory")?;

    println!("Downloading {asset_name}...");
    download_archive(&client, asset, &archive).await?;
    extract_archive(&archive, &extracted)?;

    let binary = find_binary(&extracted)?.context("Release archive has no Wally executable")?;
    stage_binary(&binary, &mut staged)?;
    staged
        .persist(&executable)
        .with_context(|| format!("Failed to replace {}", executable.display()))?;

    println!("Updated Wally from {current} to {latest}.");
    Ok(())
}

fn parse_version(tag: &str) -> Result<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag))
        .with_context(|| format!("Invalid Wally version {tag:?}"))
}

fn platform_asset_name() -> Result<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Ok("wally-x86_64-linux.tar.gz"),
        ("linux", "aarch64") => Ok("wally-aarch64-linux.tar.gz"),
        (os, arch) => bail!("Wally does not provide release binaries for {os}/{arch}"),
    }
}

async fn download_archive(client: &Client, asset: &GitHubAsset, archive: &Path) -> Result<()> {
    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .context("Failed to download the release archive")?
        .error_for_status()
        .context("Release archive request failed")?;
    let mut file = tokio::fs::File::create(archive)
        .await
        .context("Failed to create the release archive file")?;

    while let Some(chunk) = response
        .chunk()
        .await
        .context("Release download interrupted")?
    {
        file.write_all(&chunk)
            .await
            .context("Failed to save the release archive")?;
    }
    file.flush()
        .await
        .context("Failed to flush the release archive")?;
    Ok(())
}

fn extract_archive(archive: &Path, destination: &Path) -> Result<()> {
    let status = Command::new("tar")
        .args(["--no-same-owner", "--no-same-permissions", "-xzf"])
        .arg(archive)
        .arg("-C")
        .arg(destination)
        .status()
        .context("Failed to run tar to extract the release archive")?;
    anyhow::ensure!(status.success(), "Failed to extract the release archive");
    Ok(())
}

fn find_binary(directory: &Path) -> io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_file() && entry.file_name() == "wally" {
            return Ok(Some(entry.path()));
        }
        if kind.is_dir() {
            if let Some(binary) = find_binary(&entry.path())? {
                return Ok(Some(binary));
            }
        }
    }
    Ok(None)
}

fn stage_binary(binary: &Path, staged: &mut NamedTempFile) -> Result<()> {
    let binary = fs::File::open(binary).context("Failed to open the extracted executable")?;
    let mut source = BufReader::new(binary);
    let header = source.fill_buf().context("Failed to read the extracted executable")?;
    anyhow::ensure!(
        header.starts_with(b"\x7fELF"),
        "Release archive contains an invalid Linux executable"
    );
    io::copy(&mut source, staged).context("Failed to stage the new Wally executable")?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))
            .context("Failed to set executable permissions")?;
    }

    staged
        .as_file()
        .sync_all()
        .context("Failed to save the staged executable")?;
    Ok(())
}
