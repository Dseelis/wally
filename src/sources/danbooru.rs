use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;

use crate::{
    cli::{Rating, WallyConfig},
    history,
    sources::{Thumbnails, Wallpaper},
};

const API_URL: &str = "https://danbooru.donmai.us/posts.json";

#[derive(Debug, Deserialize)]
struct DanbooruPost {
    id: u64,
    rating: String,
    image_width: u32,
    image_height: u32,
    file_url: Option<String>,
    large_file_url: Option<String>,
    preview_file_url: Option<String>,
}

pub async fn search(config: &WallyConfig, show_progress: bool) -> Result<Vec<Wallpaper>> {
    let client = Client::builder()
        .user_agent("Wally/0.1.0")
        .build()
        .context("Failed to create Danbooru HTTP client")?;

    let requested_amount = config.amount as usize;
    let mut collected = Vec::with_capacity(requested_amount);
    let mut page = 1u32;
    let mut skipped_from_history = 0usize;

    if show_progress {
        println!();
        println!("🔎 Searching Danbooru...");
    }

    while collected.len() < requested_amount && page <= 100 {
        let posts = search_page(&client, config, page).await?;

        if posts.is_empty() {
            break;
        }

        for post in posts {
            let wallpaper = match convert_post(post) {
                Ok(value) => value,
                Err(_) => continue,
            };

            if history::contains(&wallpaper) {
                skipped_from_history += 1;
                continue;
            }

            collected.push(wallpaper);

            if collected.len() >= requested_amount {
                break;
            }
        }

        page += 1;
    }

    if show_progress {
        println!();
        println!("✓ Found {} new wallpapers", collected.len());

        if skipped_from_history > 0 {
            println!("↳ Skipped {} already downloaded", skipped_from_history);
        }
    }

    if collected.is_empty() {
        anyhow::bail!(
            "No new wallpapers found on Danbooru.\n\
             All matching wallpapers may already be in history."
        );
    }

    Ok(collected)
}

async fn search_page(
    client: &Client,
    config: &WallyConfig,
    page: u32,
) -> Result<Vec<DanbooruPost>> {
    let mut tags = Vec::<String>::new();

    if !config.tags.trim().is_empty() {
        for tag in config.tags.split(',') {
            let tag = tag.trim();
            if !tag.is_empty() {
                tags.push(tag.replace(' ', "_"));
            }
        }
    }

    match config.rating {
        Rating::Sfw => tags.push("rating:s".to_string()),
        Rating::Sketchy => {
            tags.push("rating:s".to_string());
            tags.push("rating:q".to_string());
        }
        Rating::Nsfw => tags.push("rating:e".to_string()),
    }

    let tag_query = tags.join(" ");

    let response = client
        .get(API_URL)
        .query(&[
            ("limit", "100"),
            ("page", &page.to_string()),
            ("tags", &tag_query),
        ])
        .send()
        .await
        .context("Failed to connect to Danbooru")?;

    let status = response.status();

    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("Danbooru API returned HTTP {}\n{}", status, body);
    }

    response
        .json::<Vec<DanbooruPost>>()
        .await
        .context("Failed to parse Danbooru response")
}

fn convert_post(post: DanbooruPost) -> Result<Wallpaper> {
    let path = post
        .file_url
        .context("Danbooru post has no downloadable file URL")?;

let preview = post
    .preview_file_url
    .or(post.large_file_url)
    .unwrap_or_else(|| path.clone());

    let file_type = detect_file_type(&path);
    let id = post.id.to_string();

    Ok(Wallpaper {
        id: id.clone(),
        url: format!("https://danbooru.donmai.us/posts/{id}"),
        purity: post.rating,
        category: "anime".to_string(),
        dimension_x: post.image_width,
        dimension_y: post.image_height,
        resolution: format!("{}x{}", post.image_width, post.image_height),
        path,
        file_type,
        thumbs: Thumbnails {
            large: preview.clone(),
            original: preview.clone(),
            small: preview,
        },
    })
}

fn detect_file_type(path: &str) -> String {
    let path = path.split('?').next().unwrap_or(path);

    if path.ends_with(".png") {
        return "image/png".to_string();
    }

    if path.ends_with(".webp") {
        return "image/webp".to_string();
    }

    if path.ends_with(".gif") {
        return "image/gif".to_string();
    }

    "image/jpeg".to_string()
}
