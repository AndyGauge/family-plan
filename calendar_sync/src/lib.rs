use anyhow::Result;
use chrono::{DateTime, Utc, Duration};
use google_calendar3::api::{Event, EventDateTime, EventReminder};
use google_calendar3::hub::CalendarHub;
use google_calendar3::*;
use mcp_authorization::*;
use mcp_core::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tracing::{info, warn, error};

/// Configuration for calendar synchronization
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CalendarSyncConfig {
    pub sync_interval_seconds: u64,
    pub max_results: i32,
    pub calendar_ids: Vec<String>, // List of calendar IDs to sync
    pub color_mapping: HashMap<String, String>, // User ID -> Color
}

/// Represents a family member's calendar data
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FamilyCalendar {
    pub user_id: String,
    pub google_calendar_id: String,
    pub display_name: String,
    pub color: String,
    pub events: Vec<CalendarEvent>,
    pub last_synced: Option<DateTime<Utc>>,
}

/// Internal representation of a calendar event
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub start_time: DateTime<Utc>,
    pub end_time: DateTime<Utc>,
    pub location: Option<String>,
    pub is_all_day: bool,
    pub attendees: Vec<String>,
    pub color_id: Option<String>,
    pub recurring_event_id: Option<String>,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
}

/// MCP Calendar Sync Service
pub struct CalendarSyncService {
    config: CalendarSyncConfig,
    auth_server: Arc<dyn McpAuthorizationProvider + Send + Sync>,
    calendar_clients: Arc<RwLock<HashMap<String, CalendarHub<hyper::client::HttpConnector>>>>,
    family_calendars: Arc<RwLock<HashMap<String, FamilyCalendar>>>,
    sync_handle: Option<tokio::task::JoinHandle<()>>,
    shutdown_signal: Arc<Mutex<Option<tokio::sync::oneshot::Sender<()>>>>,
}

impl CalendarSyncService {
    /// Create a new calendar sync service
    pub fn new(
        config: CalendarSyncConfig,
        auth_server: Arc<dyn McpAuthorizationProvider + Send + Sync>,
    ) -> Self {
        Self {
            config,
            auth_server,
            calendar_clients: Arc::new(RwLock::new(HashMap::new())),
            family_calendars: Arc::new(RwLock::new(HashMap::new())),
            sync_handle: None,
            shutdown_signal: Arc::new(Mutex::new(None)),
        }
    }

    /// Start the calendar synchronization service
    pub async fn start(&mut self) -> Result<()> {
        info!("Starting calendar sync service");
        
        // Set up shutdown signal
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        *self.shutdown_signal.lock().await = Some(shutdown_tx);
        
        // Clone references for the sync task
        let config = self.config.clone();
        let auth_server = Arc::clone(&self.auth_server);
        let calendar_clients = Arc::clone(&self.calendar_clients);
        let family_calendars = Arc::clone(&self.family_calendars);
        let mut shutdown_rx = Some(shutdown_rx);
        
        // Start the sync task
        self.sync_handle = Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(config.sync_interval_seconds));
            
            loop {
                tokio::select! {
                    _ = interval.tick() => {
                        if let Err(e) = Self::sync_all_calendars(
                            &config,
                            &auth_server,
                            &calendar_clients,
                            &family_calendars,
                        ).await {
                            error!("Error during calendar sync: {}", e);
                        }
                    }
                    Some(mut rx) = &mut shutdown_rx => {
                        if let Err(e) = rx.await {
                            warn!("Shutdown channel error: {}", e);
                        }
                        info!("Received shutdown signal, stopping sync task");
                        break;
                    }
                }
            }
        }));
        
        Ok(())
    }

    /// Stop the calendar synchronization service
    pub async fn stop(&mut self) -> Result<()> {
        info!("Stopping calendar sync service");
        
        // Send shutdown signal
        if let Some(tx) = self.shutdown_signal.lock().await.take() {
            let _ = tx.send(());
        }
        
        // Wait for sync task to complete
        if let Some(handle) = self.sync_handle.take() {
            let _ = handle.await;
        }
        
        Ok(())
    }

    /// Perform synchronization for all calendars
    async fn sync_all_calendars(
        config: &CalendarSyncConfig,
        auth_server: &Arc<dyn McpAuthorizationProvider + Send + Sync>,
        calendar_clients: &Arc<RwLock<HashMap<String, CalendarHub<hyper::client::HttpConnector>>>>,
        family_calendars: &Arc<RwLock<HashMap<String, FamilyCalendar>>>,
    ) -> Result<()> {
        info!("Starting calendar synchronization cycle");
        
        // Get all authorized users from the auth server
        let authorized_users = match auth_server.get_authorized_users().await {
            Ok(users) => users,
            Err(e) => {
                warn!("Failed to get authorized users: {}", e);
                return Ok(());
            }
        };
        
        // Sync each user's calendar
        for user_id in authorized_users {
            if let Err(e) = Self::sync_user_calendar(
                &user_id,
                config,
                auth_server,
                calendar_clients,
                family_calendars,
            ).await {
                error!("Failed to sync calendar for user {}: {}", user_id, e);
                // Continue with other users
            }
        }
        
        info!("Completed calendar synchronization cycle");
        Ok(())
    }

    /// Synchronize a single user's calendar
    async fn sync_user_calendar(
        user_id: &str,
        config: &CalendarSyncConfig,
        auth_server: &Arc<dyn McpAuthorizationProvider + Send + Sync>,
        calendar_clients: &Arc<RwLock<HashMap<String, CalendarHub<hyper::client::HttpConnector>>>>,
        family_calendars: &Arc<RwLock<HashMap<String, FamilyCalendar>>>,
    ) -> Result<()> {
        info!("Syncing calendar for user {}", user_id);
        
        // Get user's access token from auth server
        let token = match auth_server.get_access_token(user_id).await {
            Ok(Some(token)) => token,
            Ok(None) => {
                warn!("No access token found for user {}", user_id);
                return Ok(());
            }
            Err(e) => {
                warn!("Failed to get access token for user {}: {}", user_id, e);
                return Err(e);
            }
        };
        
        // Get or create calendar client for this user
        let calendar_hub = {
            let mut clients = calendar_clients.write().await;
            if !clients.contains_key(user_id) {
                // Create new calendar client
                let connector = hyper::client::HttpConnector::new();
                let client = hyper::Client::builder().build::<_, hyper::Body>(connector);
                let hub = CalendarHub::new(client, hyper_rustls::HttpsConnectorBuilder::new()
                    .with_native_roots()
                    .https_or_http()
                    .enable_http1()
                    .enable_http2()
                    .build());
                
                clients.insert(user_id.to_string(), hub);
            }
            clients.get(user_id).cloned().expect("Client should exist after insertion")
        };
        
        // Determine which calendars to sync for this user
        let calendar_ids = if config.calendar_ids.is_empty() {
            // Sync primary calendar if no specific IDs provided
            vec!["primary".to_string()]
        } else {
            config.calendar_ids.clone()
        };
        
        // Fetch events from each calendar
        let mut all_events = Vec::new();
        
        for calendar_id in &calendar_ids {
            match Self::fetch_calendar_events(
                &calendar_hub,
                calendar_id,
                &token,
                config.max_results,
            ).await {
                Ok(events) => {
                    all_events.extend(events);
                }
                Err(e) => {
                    warn!("Failed to fetch events from calendar {}: {}", calendar_id, e);
                }
            }
        }
        
        // Convert Google events to our internal format
        let calendar_events: Vec<CalendarEvent> = all_events
            .into_iter()
            .filter_map(|event| Self::convert_google_event(event))
            .collect();
        
        // Get user's display name and color
        let display_name = Self::get_user_display_name(user_id, auth_server).await?;
        let color = config.color_mapping.get(user_id)
            .cloned()
            .unwrap_or_else(|| "#3498db".to_string()); // Default blue
        
        // Update or create family calendar entry
        let mut calendars = family_calendars.write().await;
        let calendar_entry = FamilyCalendar {
            user_id: user_id.to_string(),
            google_calendar_id: calendar_ids.first().cloned().unwrap_or_else(|| "primary".to_string()),
            display_name,
            color,
            events: calendar_events,
            last_synced: Some(Utc::now()),
        };
        
        calendars.insert(user_id.to_string(), calendar_entry);
        
        info!("Synced {} events for user {}", calendar_events.len(), user_id);
        Ok(())
    }

    /// Fetch events from a specific Google Calendar
    async fn fetch_calendar_events(
        hub: &CalendarHub<hyper::client::HttpConnector>,
        calendar_id: &str,
        access_token: &str,
        max_results: i32,
    ) -> Result<Vec<Event>> {
        let mut request = hub.events().list(calendar_id);
        request = request.max_results(max_results)
            .single_events(true)
            .order_by("startTime");
        
        // Add the access token to the request
        let mut req = request
            .param("access_token", access_token)
            .doit()
            .await?;
        
        Ok(req.1.items.unwrap_or_default())
    }

    /// Convert a Google Calendar event to our internal format
    fn convert_google_event(event: Event) -> Option<CalendarEvent> {
        let id = event.id?;
        let title = event.summary.unwrap_or_else(|| "(No title)".to_string());
        let description = event.description;
        
        // Parse start time
        let start_time = Self::parse_event_time(event.start)?;
        let end_time = Self::parse_event_time(event.end)?;
        
        let location = event.location;
        let is_all_day = matches!(event.start, Some(EventDateTime { date: Some(_), date_time: None }));
        
        // Parse attendees
        let attendees = event.attendees
            .unwrap_or_default()
            .into_iter()
            .filter_map(|a| a.email)
            .collect();
        
        let color_id = event.color_id;
        let recurring_event_id = event.recurring_event_id;
        let created = event.created?.unwrap_or_else(Utc::now);
        let updated = event.updated?.unwrap_or_else(Utc::now);
        
        Some(CalendarEvent {
            id,
            title,
            description,
            start_time,
            end_time,
            location,
            is_all_day,
            attendees,
            color_id,
            recurring_event_id,
            created,
            updated,
        })
    }

    /// Parse event time from Google's format
    fn parse_event_time(time: Option<EventDateTime>) -> Option<DateTime<Utc>> {
        match time {
            Some(EventDateTime { date_time: Some(dt), .. }) => {
                // Parse RFC3339 timestamp
                DateTime::parse_from_rfc3339(&dt)
                    .ok()
                    .map(|dt| dt.with_timezone(&Utc))
            }
            Some(EventDateTime { date: Some(d), .. }) => {
                // Parse date-only (all-day event)
                // Assume UTC timezone at start of day
                NaiveDate::parse_from_str(&d, "%Y-%m-%d")
                    .ok()
                    .and_then(|date| date.and_hms_opt(0, 0, 0))
                    .map(|dt| DateTime::from_utc(dt, Utc))
            }
            _ => None,
        }
    }

    /// Get user's display name from auth server or Google profile
    async fn get_user_display_name(
        user_id: &str,
        auth_server: &Arc<dyn McpAuthorizationProvider + Send + Sync>
    ) -> Result<String> {
        // Try to get from auth server first
        if let Ok(Some(profile)) = auth_server.get_user_profile(user_id).await {
            if let Some(name) = profile.get("name").and_then(|v| v.as_str()) {
                return Ok(name.to_string());
            }
            if let Some(email) = profile.get("email").and_then(|v| v.as_str()) {
                // Use part before @ as display name
                if let Some(at_pos) = email.find('@') {
                    return Ok(email[..at_pos].to_string());
                }
                return Ok(email.to_string());
            }
        }
        
        // Fallback to user ID
        Ok(user_id.to_string())
    }

    /// Get calendar data for a specific user
    pub async fn get_user_calendar(&self, user_id: &str) -> Option<FamilyCalendar> {
        let calendars = self.family_calendars.read().await;
        calendars.get(user_id).cloned()
    }

    /// Get all family calendars
    pub async fn get_all_calendars(&self) -> Vec<FamilyCalendar> {
        let calendars = self.family_calendars.read().await;
        calendars.values().cloned().collect()
    }

    /// Create a new event on a user's calendar
    pub async fn create_event(
        &self,
        user_id: &str,
        event: &CalendarEvent,
    ) -> Result<String> {
        // Get user's access token
        let token = match self.auth_server.get_access_token(user_id).await {
            Ok(Some(token)) => token,
            Ok(None) => return Err(anyhow::anyhow!("No access token for user {}", user_id)),
            Err(e) => return Err(anyhow::anyhow!("Failed to get access token: {}", e)),
        };
        
        // Get calendar client
        let calendar_hub = {
            let clients = self.calendar_clients.read().await;
            clients.get(user_id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("No calendar client for user {}", user_id))?
        };
        
        // Convert our event to Google format
        let mut google_event = Event::default();
        google_event.summary = Some(event.title.clone());
        google_event.description = event.description.clone();
        google_event.location = event.location.clone();
        
        // Set start and end times
        google_event.start = Some(EventDateTime {
            date_time: Some(event.start_time.to_rfc3339()),
            date_none_: false,
            date: None,
            time_zone: None,
        });
        
        google_event.end = Some(EventDateTime {
            date_time: Some(event.end_time.to_rfc3339()),
            date_none_: false,
            date: None,
            time_zone: None,
        });
        
        if event.is_all_day {
            // For all-day events, use date instead of date_time
            google_event.start = Some(EventDateTime {
                date_time: None,
                date_none_: false,
                date: Some(event.start_time.format("%Y-%m-%d").to_string()),
                time_zone: None,
            });
            
            google_event.end = Some(EventDateTime {
                date_time: None,
                date_none_: false,
                date: Some(event.end_time.format("%Y-%m-%d").to_string()),
                time_zone: None,
            });
        }
        
        // Add color if specified
        if let Some(color_id) = &event.color_id {
            google_event.color_id = Some(color_id.clone());
        }
        
        // Insert the event
        let calendar_id = "primary"; // In a real app, this would come from user settings
        let mut request = calendar_hub.events().insert(google_event, calendar_id);
        request = request.param("access_token", &token);
        
        let (_response, event_result) = request.await?;
        let event_id = event_result.id.expect("Created event should have an ID");
        
        info!("Created event {} for user {}", event_id, user_id);
        Ok(event_id)
    }
    
    /// Update an existing event
    pub async fn update_event(
        &self,
        user_id: &str,
        event_id: &str,
        event: &CalendarEvent,
    ) -> Result<()> {
        // Similar to create_event but uses update method
        // Implementation omitted for brevity
        Ok(())
    }
    
    /// Delete an event
    pub async fn delete_event(&self, user_id: &str, event_id: &str) -> Result<()> {
        // Implementation omitted for brevity
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    
    struct MockAuthProvider {
        tokens: HashMap<String, String>,
        profiles: HashMap<String, HashMap<String, serde_json::Value>>,
    }
    
    #[async_trait::async_trait]
    impl McpAuthorizationProvider for MockAuthProvider {
        async fn validate_token(&self, token: &str) -> Result<Option<String>> {
            for (user_id, t) in &self.tokens {
                if t == token {
                    return Ok(Some(user_id.clone()));
                }
            }
            Ok(None)
        }
        
        async fn get_access_token(&self, user_id: &str) -> Result<Option<String>> {
            Ok(self.tokens.get(user_id).cloned())
        }
        
        async fn get_user_profile(&self, user_id: &str) -> Result<Option<HashMap<String, serde_json::Value>>> {
            Ok(self.profiles.get(user_id).cloned())
        }
        
        async fn get_authorized_users(&self) -> Result<Vec<String>> {
            Ok(self.tokens.keys().cloned().collect())
        }
    }
    
    #[tokio::test]
    async fn test_calendar_sync_service_creation() {
        let mock_auth = Arc::new(MockAuthProvider {
            tokens: HashMap::new(),
            profiles: HashMap::new(),
        });
        
        let config = CalendarSyncConfig {
            sync_interval_seconds: 30,
            max_results: 100,
            calendar_ids: vec![],
            color_mapping: HashMap::new(),
        };
        
        let service = CalendarSyncService::new(config, mock_auth);
        assert_eq!(service.config.sync_interval_seconds, 30);
    }
}