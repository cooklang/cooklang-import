use base64::{engine::general_purpose::STANDARD, Engine as _};
use log::debug;
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::error::Error;
// Note: Path and fs imports commented out as the functions using them are currently unused
// use std::path::Path;
// use tokio::fs;

/// Represents the source of an image for OCR processing
#[derive(Debug, Clone)]
pub enum ImageSource {
    /// Image from a file path
    Path(String),
    /// Image as base64-encoded data
    Base64(String),
}

/// Main entry point for extracting text from an image source
///
/// Routes to the appropriate handler based on the image source type
///
/// # Arguments
/// * `source` - The image source (file path or base64 data)
///
/// # Returns
/// The extracted text from the image
///
/// # Errors
/// Returns an error if OCR processing fails
pub async fn extract(source: &ImageSource) -> Result<String, Box<dyn Error + Send + Sync>> {
    match source {
        ImageSource::Path(path) => extract_from_file(path).await,
        ImageSource::Base64(data) => extract_from_base64(data).await,
    }
}

/// Extracts text from an image file
///
/// # Arguments
/// * `path` - Path to the image file
///
/// # Returns
/// The extracted text from the image
async fn extract_from_file(path: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
    let image_data = tokio::fs::read(path).await?;
    let base64 = STANDARD.encode(&image_data);
    call_google_vision(&base64).await
}

/// Extracts text from base64-encoded image data
///
/// # Arguments
/// * `data` - Base64-encoded image data
///
/// # Returns
/// The extracted text from the image
async fn extract_from_base64(data: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
    call_google_vision(data).await
}

/// Calls the Google Cloud Vision API to perform OCR on base64-encoded image data
///
/// # Arguments
/// * `base64_image` - Base64-encoded image data
///
/// # Returns
/// The extracted text from the image
async fn call_google_vision(base64_image: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
    // Get API key from environment
    let api_key = std::env::var("GOOGLE_API_KEY")
        .map_err(|_| "GOOGLE_API_KEY environment variable not set")?;

    debug!("Sending OCR request to Google Vision API");

    let response = vision_request(&api_key, base64_image).send().await?;

    // Check for HTTP errors
    if !response.status().is_success() {
        let status = response.status();
        let error_text = response.text().await?;
        return Err(format!("Google Vision API error ({}): {}", status, error_text).into());
    }

    let response_body: Value = response.json().await?;
    debug!("Google Vision API response: {:?}", response_body);

    // Extract text from response
    // The API returns all detected text in the first annotation's description
    let text = response_body["responses"][0]["fullTextAnnotation"]["text"]
        .as_str()
        .ok_or("No text found in image")?
        .to_string();

    if text.trim().is_empty() {
        return Err("No text detected in image".into());
    }

    debug!("Extracted text from image: {} characters", text.len());

    Ok(text)
}

/// The key goes in a header: errors of the HTTP client print the address.
fn vision_request(api_key: &str, base64_image: &str) -> RequestBuilder {
    Client::new()
        .post("https://vision.googleapis.com/v1/images:annotate")
        .header("x-goog-api-key", api_key)
        .header("Accept-Encoding", "identity")
        .json(&json!({
            "requests": [{
                "image": {
                    "content": base64_image
                },
                "features": [{
                    "type": "TEXT_DETECTION"
                }]
            }]
        }))
}

// Note: These functions are currently unused but may be needed for future direct OCR support
// They have been commented out to avoid dead code warnings
/*
/// Performs OCR on an image file using Google Cloud Vision API
///
/// # Arguments
/// * `image_path` - Path to the image file
///
/// # Returns
/// The extracted text from the image
///
/// # Errors
/// Returns an error if:
/// - The image file cannot be read
/// - The Google Vision API request fails
/// - The API key is not set
pub async fn ocr_image_file(image_path: &Path) -> Result<String, Box<dyn Error + Send + Sync>> {
    // Read the image file
    let image_data = fs::read(image_path).await?;

    // Perform OCR
    ocr_image_data(&image_data).await
}

/// Performs OCR on image data using Google Cloud Vision API
///
/// # Arguments
/// * `image_data` - Raw image bytes
///
/// # Returns
/// The extracted text from the image
///
/// # Errors
/// Returns an error if:
/// - The Google Vision API request fails
/// - The GOOGLE_API_KEY environment variable is not set
pub async fn ocr_image_data(image_data: &[u8]) -> Result<String, Box<dyn Error + Send + Sync>> {
    // Base64 encode the image
    let base64_image = STANDARD.encode(image_data);

    // Use the common implementation
    call_google_vision(&base64_image).await
}
*/

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_encoding() {
        let data = b"test data";
        let encoded = STANDARD.encode(data);
        assert!(!encoded.is_empty());
    }

    #[test]
    fn the_key_is_not_in_the_address() {
        let request = vision_request("test-key", "aW1hZ2U=").build().unwrap();
        assert!(!request.url().as_str().contains("test-key"));
        assert_eq!(request.headers()["x-goog-api-key"], "test-key");
    }

    #[tokio::test]
    async fn test_ocr_requires_api_key() {
        // Clear the env var if it exists
        let original_key = std::env::var("GOOGLE_API_KEY").ok();
        std::env::remove_var("GOOGLE_API_KEY");

        // Test using call_google_vision directly
        let fake_base64_image = STANDARD.encode(b"fake image data");
        let result = call_google_vision(&fake_base64_image).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("GOOGLE_API_KEY"));

        // Restore original key if it existed
        if let Some(key) = original_key {
            std::env::set_var("GOOGLE_API_KEY", key);
        }
    }
}
