use anyhow::Result;
use chrono::{Utc, Duration};
use jsonwebtoken::{encode, decode, Header, Validation, EncodingKey, DecodingKey};
use mcp_authorization::*;
use mcp_core::*;
use oauth2::*;
use oauth2::basic::BasicClient;
use oauth2::reqwest::async_http_client;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{info, warn, error};

/// Google OAuth2 configuration
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GoogleOAuthConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_url: String,
    pub auth_url: String,
    pub token_url: String,
}

/// JWT claims for MCP tokens
#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    sub: String,      // Subject (user ID)
    exp: usize,       // Expiration time (UTC timestamp)
    iat: usize,       // Issued at time
    scopes: Vec<String>, // Granted scopes
}

/// MCP Authorization Server implementation for Google OAuth2
pub struct GoogleMcpAuthServer {
    oauth_client: BasicClient,
    jwt_secret: String,
    token_duration: Duration,
    active_sessions: Arc<Mutex<std::collections::HashMap<String, UserSession>>>,
}

#[derive(Debug, Clone)]
pub struct UserSession {
    pub user_id: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: chrono::DateTime<Utc>,
    pub scopes: Vec<String>,
}

impl GoogleMcpAuthServer {
    /// Create a new Google MCP Authorization Server
    pub fn new(config: GoogleOAuthConfig, jwt_secret: String) -> Self {
        let client = BasicClient::new(
            ClientId::new(config.client_id),
            Some(ClientSecret::new(config.client_secret)),
            AuthUrl::new(config.auth_url).expect("Invalid auth URL"),
            Some(TokenUrl::new(config.token_url).expect("Invalid token URL")),
        )
        .set_redirect_uri(RedirectUrl::new(config.redirect_url).expect("Invalid redirect URL"));

        Self {
            oauth_client: client,
            jwt_secret,
            token_duration: Duration::hours(1), // Tokens valid for 1 hour
            active_sessions: Arc::new(Mutex::new(std::collections::HashMap::new())),
        }
    }

    /// Initiate Google OAuth2 flow
    pub async fn initiate_auth(&self, state: Option<String>) -> Result<(String, String)> {
        let (auth_url, csrf_state) = self.oauth_client
            .authorize_url(CsrfToken::new_random)
            .add_scope(Scope::new(
                "https://www.googleapis.com/auth/calendar".to_string()
            ))
            .add_scope(Scope::new(
                "https://www.googleapis.com/auth/calendar.events".to_string()
            ))
            .url();

        let state_param = state.unwrap_or_else(|| csrf_state.secret().to_string());
        
        Ok((auth_url.to_string(), state_param))
    }

    /// Handle OAuth2 callback and create MCP token
    pub async fn handle_callback(
        &self,
        code: String,
        state: String,
        expected_state: Option<String>
    ) -> Result<String> {
        // Verify state parameter to prevent CSRF
        if let Some(expected) = expected_state {
            if expected != state {
                return Err(anyhow::anyhow!("Invalid state parameter"));
            }
        }

        // Exchange code for tokens
        let token_result = self.oauth_client
            .exchange_code(AuthorizationCode::new(code))
            .request_async(async_http_client)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to exchange code for token: {}", e))?;

        // Get user info from Google
        let user_info = self.fetch_user_info(&token_result.access_token().secret()).await?;
        
        // Create user session
        let session = UserSession {
            user_id: user_info.id.clone(),
            access_token: token_result.access_token().secret().to_string(),
            refresh_token: token_result.refresh_token().map(|t| t.secret().to_string()),
            expires_at: Utc::now() + self.token_duration,
            scopes: token_result.scopes().cloned().unwrap_or_default(),
        };

        // Store session
        {
            let mut sessions = self.active_sessions.lock().await;
            sessions.insert(user_info.id.clone(), session);
        }

        // Generate MCP token
        let mcp_token = self.create_mcp_token(&user_info.id)?;

        info!("Created MCP token for user {}", user_info.id);
        Ok(mcp_token)
    }

    /// Fetch user info from Google API
    async fn fetch_user_info(&self, access_token: &str) -> Result<GoogleUserInfo> {
        let client = reqwest::Client::new();
        let response = client
            .get("https://www.googleapis.com/oauth2/v2/userinfo")
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("Failed to fetch user info: {}", e))?
            .json::<GoogleUserInfo>()
            .await
            .map_err(|e| anyhow::anyhow!("Failed to parse user info: {}", e))?;

        Ok(response)
    }

    /// Create an MCP token for the user
    fn create_mcp_token(&self, user_id: &str) -> Result<String> {
        let now = Utc::now();
        let iat = now.timestamp() as usize;
        let exp = (now + self.token_duration).timestamp() as usize;

        let claims = Claims {
            sub: user_id.to_string(),
            exp,
            iat,
            scopes: vec![
                "calendar.read".to_string(),
                "calendar.write".to_string(),
                "mcp.connect".to_string(),
            ],
        };

        let token = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.jwt_secret.as_ref()),
        )
        .map_err(|e| anyhow::anyhow!("Failed to encode JWT: {}", e))?;

        Ok(token)
    }

    /// Validate an MCP token and return user info if valid
    pub async fn validate_mcp_token(&self, token: &str) -> Result<Option<UserSession>> {
        let validation = Validation::default();
        
        let token_data = decode::<Claims>(
            token,
            &DecodingKey::from_secret(self.jwt_secret.as_ref()),
            &validation,
        )
        .map_err(|e| anyhow::anyhow!("Invalid token: {}", e))?;

        // Check expiration
        if token_data.claims.exp < Utc::now().timestamp() as usize {
            return Ok(None); // Token expired
        }

        // Check if session still exists
        let sessions = self.active_sessions.lock().await;
        let session = sessions.get(&token_data.claims.sub).cloned();

        Ok(session)
    }

    /// Refresh user's access token using refresh token
    pub async fn refresh_token(&self, refresh_token: &str) -> Result<String> {
        let token_result = self.oauth_client
            .exchange_refresh_token(RefreshToken::new(refresh_token.to_string()))
            .request_async(async_http_client)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to refresh token: {}", e))?;

        Ok(token_result.access_token().secret().to_string())
    }

    /// Revoke user session (logout)
    pub async fn revoke_session(&self, user_id: &str) -> Result<()> {
        let mut sessions = self.active_sessions.lock().await;
        sessions.remove(user_id);
        
        info!("Revoked session for user {}", user_id);
        Ok(())
    }
}

/// Google user info response
#[derive(Debug, Deserialize, Serialize)]
struct GoogleUserInfo {
    id: String,
    email: String,
    verified_email: bool,
    name: String,
    given_name: String,
    family_name: String,
    picture: String,
    locale: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[tokio::test]
    async fn test_create_and_validate_token() {
        let config = GoogleOAuthConfig {
            client_id: "test_client".to_string(),
            client_secret: "test_secret".to_string(),
            redirect_url: "http://localhost/callback".to_string(),
            auth_url: "https://accounts.google.com/o/oauth2/auth".to_string(),
            token_url: "https://oauth2.googleapis.com/token".to_string(),
        };

        let server = GoogleMcpAuthServer::new(config, "test_secret".repeat(32));
        
        // Create a token
        let token = server.create_mcp_token("test_user").expect("Failed to create token");
        
        // Validate the token
        let session = server.validate_mcp_token(&token)
            .await
            .expect("Failed to validate token")
            .expect("Token should be valid");
        
        assert_eq!(session.user_id, "test_user");
        assert!(session.expires_at > Utc::now());
    }
}