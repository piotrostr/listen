use super::TwitterApiError;
use serde::{Deserialize, Serialize};

pub struct TwitterApiClient {
    api_key: String,
    base_url: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TwitterApiResponseError {
    pub error: u32,
    pub message: String,
}

impl std::fmt::Display for TwitterApiResponseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Error {}: {}", self.error, self.message)
    }
}

impl TwitterApiClient {
    pub(super) fn from_config(
        read: impl Fn(&str) -> Option<String>,
    ) -> anyhow::Result<Self> {
        let provider = read("TWITTERAPI_PROVIDER").unwrap_or_default();
        let (name, base_url) = match provider.trim() {
            "" | "twitterapi.io" => ("TWITTERAPI_API_KEY", None),
            "blipbird" => (
                "BLIPBIRD_API_KEY",
                Some("https://api.blipbird.com".to_string()),
            ),
            _ => anyhow::bail!("Unknown TWITTERAPI_PROVIDER"),
        };
        let key = read(name).unwrap_or_default();
        anyhow::ensure!(!key.trim().is_empty(), "Missing {name}");
        Ok(Self::new(key.trim().to_string(), base_url))
    }

    pub fn new(api_key: String, base_url: Option<String>) -> Self {
        Self {
            api_key,
            base_url: base_url
                .unwrap_or_else(|| "https://api.twitterapi.io".to_string()),
        }
    }

    pub async fn request<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        params: Option<std::collections::HashMap<String, String>>,
    ) -> Result<T, TwitterApiError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(TwitterApiError::RequestError)?;
        let mut request = client
            .get(format!("{}{}", self.base_url, endpoint))
            .header("X-API-Key", &self.api_key);
        if let Some(mut params) = params {
            params.retain(|_, value| !value.is_empty());
            request = request.query(&params);
        }

        let response = request
            .send()
            .await
            .map_err(TwitterApiError::RequestError)?;

        if response.status() == reqwest::StatusCode::GONE
            && self.base_url == "https://api.twitterapi.io"
        {
            return Err(TwitterApiError::ApiError(TwitterApiResponseError {
                error: 410,
                message: "TwitterAPI.io shut down. Set TWITTERAPI_PROVIDER=blipbird and BLIPBIRD_API_KEY to resume reads.".into(),
            }));
        }
        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();

            let error =
                serde_json::from_str::<TwitterApiResponseError>(&error_text)
                    .map_err(|e| {
                        TwitterApiError::DeserializeError(e, error_text)
                    })?;

            return Err(TwitterApiError::ApiError(error));
        }

        // Get the response text first so we can inspect it on error
        let text =
            response.text().await.map_err(TwitterApiError::ParseError)?;

        tracing::debug!("Twitter API Response: {}", text);

        // Try to parse the JSON
        match serde_json::from_str::<T>(&text) {
            Ok(data) => Ok(data),
            Err(e) => Err(TwitterApiError::DeserializeError(e, text)),
        }
    }
}

#[cfg(test)]
mod provider_tests {
    use super::TwitterApiClient;

    #[test]
    fn legacy_key_stays_on_its_origin() {
        let client = TwitterApiClient::from_config(|name| match name {
            "TWITTERAPI_API_KEY" => Some("legacy".into()),
            "BLIPBIRD_API_KEY" => Some("other".into()),
            _ => None,
        }).unwrap();
        assert_eq!(client.api_key, "legacy");
        assert_eq!(client.base_url, "https://api.twitterapi.io");
    }

    #[test]
    fn selected_provider_only_reads_its_own_key() {
        let client = TwitterApiClient::from_config(|name| match name {
            "TWITTERAPI_PROVIDER" => Some("blipbird".into()),
            "BLIPBIRD_API_KEY" => Some(" new ".into()),
            _ => panic!("unexpected credential lookup"),
        }).unwrap();
        assert_eq!(client.api_key, "new");
        assert_eq!(client.base_url, "https://api.blipbird.com");
    }

    #[test]
    fn missing_keys_and_unknown_providers_are_errors() {
        for provider in ["", "blipbird", "other"] {
            let result = TwitterApiClient::from_config(|name| {
                (name == "TWITTERAPI_PROVIDER").then(|| provider.into())
            });
            assert!(result.is_err());
        }
    }
}
