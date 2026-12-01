use std::path::PathBuf;

use anyhow::{Context, Result};
use image::{DynamicImage, ImageBuffer, Rgba};
use reqwest::Client;
use tokio::fs;
use tokio::io::AsyncWriteExt;

use crate::{
    history,
    sources::Wallpaper,
};

pub async fn load_previews(
    wallpapers: &[Wallpaper],
    show_progress: bool,
) -> Result<Vec<DynamicImage>> {
    let client = Client::builder()
        .user_agent("Wally/0.1.0")
        .build()
        .context("Failed to create HTTP client")?;

    let mut images =
        Vec::with_capacity(wallpapers.len());

    if show_progress {
        println!();
        println!("🖼 Loading previews...");
    }

    let mut failed = 0usize;

    for (index, wallpaper) in wallpapers.iter().enumerate() {
        if show_progress {
            print!(
                "\rLoading preview {}/{}...",
                index + 1,
                wallpapers.len()
            );
        }

        let result = async {
            let response = client
                .get(&wallpaper.thumbs.large)
                .send()
                .await
                .with_context(|| {
                    format!(
                        "Failed to download preview {}",
                        wallpaper.id
                    )
                })?;

            if !response.status().is_success() {
                anyhow::bail!(
                    "Preview returned HTTP {}",
                    response.status()
                );
            }

            let bytes = response
                .bytes()
                .await
                .with_context(|| {
                    format!(
                        "Failed to read preview {}",
                        wallpaper.id
                    )
                })?;

            let image =
                image::load_from_memory(&bytes)
                    .with_context(|| {
                        format!(
                            "Failed to decode preview {}",
                            wallpaper.id
                        )
                    })?;

            Ok::<DynamicImage, anyhow::Error>(image)
        }
        .await;

        match result {
            Ok(image) => {
                images.push(image);
            }

            Err(error) => {
                failed += 1;

                if show_progress {
                    println!();
                    println!(
                        "⚠ Failed to load preview {}: {}",
                        wallpaper.id,
                        error
                    );
                    println!("  ↳ Using placeholder.");
                }

                images.push(create_placeholder());
            }
        }
    }

    if show_progress {
        println!();

        if failed == 0 {
            println!("✓ Previews loaded!");
        } else {
            println!(
                "✓ Previews loaded: {}/{}",
                wallpapers.len() - failed,
                wallpapers.len()
            );
            println!(
                "↳ {} preview(s) could not be decoded.",
                failed
            );
        }
    }

    Ok(images)
}

fn create_placeholder() -> DynamicImage {
    let width = 320;
    let height = 180;

    let image = ImageBuffer::from_fn(
        width,
        height,
        |x, y| {
            let border =
                x < 4
                    || y < 4
                    || x >= width - 4
                    || y >= height - 4;

            if border {
                Rgba([180, 180, 180, 255])
            } else {
                Rgba([35, 35, 35, 255])
            }
        },
    );

    DynamicImage::ImageRgba8(image)
}

pub async fn download_wallpaper(
    wallpaper: &Wallpaper,
    directory: &str,
) -> Result<PathBuf> {
    let directory =
        expand_home(directory);

    fs::create_dir_all(&directory)
        .await
        .with_context(|| {
            format!(
                "Failed to create directory: {}",
                directory.display()
            )
        })?;

    let extension =
        extension_from_wallpaper(wallpaper);

    let filename = format!(
        "{}_{}.{}",
        wallpaper.id,
        wallpaper.dimension_x,
        extension
    );

    let path = directory.join(filename);

    if fs::try_exists(&path)
        .await
        .unwrap_or(false)
    {
        println!(
            "✓ Already downloaded: {}",
            path.display()
        );

        if !history::contains(wallpaper) {
            history::add(wallpaper, &path)?;
        }

        return Ok(path);
    }

    let client = Client::builder()
        .user_agent("Wally/0.1.0")
        .build()
        .context("Failed to create HTTP client")?;

    println!(
        "⬇ Downloading {}...",
        wallpaper.id
    );

    let response = client
        .get(&wallpaper.path)
        .send()
        .await
        .with_context(|| {
            format!(
                "Failed to download wallpaper {}",
                wallpaper.id
            )
        })?;

    if !response.status().is_success() {
        anyhow::bail!(
            "Failed to download {}: HTTP {}",
            wallpaper.id,
            response.status()
        );
    }

    let bytes = response
        .bytes()
        .await
        .with_context(|| {
            format!(
                "Failed to read wallpaper {}",
                wallpaper.id
            )
        })?;

    let temp_path =
        path.with_extension(
            format!("{extension}.part")
        );

    let mut file =
        fs::File::create(&temp_path)
            .await
            .with_context(|| {
                format!(
                    "Failed to create temporary file {}",
                    temp_path.display()
                )
            })?;

    file.write_all(&bytes)
        .await
        .with_context(|| {
            format!(
                "Failed to write temporary file {}",
                temp_path.display()
            )
        })?;

    file.sync_all()
        .await
        .with_context(|| {
            format!(
                "Failed to sync temporary file {}",
                temp_path.display()
            )
        })?;

    drop(file);

    fs::rename(&temp_path, &path)
        .await
        .with_context(|| {
            format!(
                "Failed to finalize wallpaper {}",
                path.display()
            )
        })?;

    history::add(wallpaper, &path)
        .context(
            "Wallpaper downloaded, but failed to save history"
        )?;

    println!(
        "✓ Saved: {}",
        path.display()
    );

    Ok(path)
}

fn extension_from_wallpaper(
    wallpaper: &Wallpaper,
) -> &str {
    match wallpaper.file_type.as_str() {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/jpeg" => "jpg",
        _ => "jpg",
    }
}

fn expand_home(
    path: &str,
) -> PathBuf {
    if path == "~" {
        return dirs::home_dir()
            .unwrap_or_else(
                || PathBuf::from(".")
            );
    }

    if let Some(rest) =
        path.strip_prefix("~/")
    {
        if let Some(home) =
            dirs::home_dir()
        {
            return home.join(rest);
        }
    }

    PathBuf::from(path)
}