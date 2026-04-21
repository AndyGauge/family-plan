# Family Plan Scheduler App - Exhaustive Plan

## Vision
A collaborative personal assistant for families to manage schedules, chores, goals, and resources using Google Calendar synchronization, AI-powered features, and real-time updates via MCP-first architecture.

## Core Features
1. Google Account Integration (OAuth2)
   - Calendar synchronization (read/write)
   - Color-coded calendar views per family member
2. Real-time Dashboard
   - Server-Sent Events (SSE) via MCP for live updates
   - MCP-first architecture for all client-server communication
3. AI Features
   - Gemini API for natural language querying
   - AI-generated UI suggestions ("Click here to send" actions)
   - Smart scheduling suggestions
4. Task Management
   - Daily check-offs
   - Recurring tasks (daily, weekly, monthly)
   - Resource management (rooms, equipment, vehicles)
   - Conflict detection (double-booking prevention)
5. Family Coordination
   - Availability tracking (see who is free when)
   - Shared chores and appointments
   - Personal goals (workouts, habits)
   - Vacation planning
6. Alerts & Notifications
   - Past-due task alerts
   - Upcoming event reminders
   - Customizable notification preferences

## Technical Architecture
### MCP-First Approach
- All communication between client and server happens via MCP primitives
- Authentication handled by mcp_authorization crate
- Real-time data sync via MCP streams
- UI state updates driven by MCP events

### Tech Stack
- Language: Rust
- Frontend: Leptos (compiled to WASM)
- Backend: Warp or Axum HTTP server with MCP integration
- Authentication: mcp_authorization (custom crate)
- Calendar API: Google Calendar API
- AI: Gemini API
- State Management: Leptos signals + MCP sync
- Build: Cargo + Trunk (for Leptos)

### System Components
1. **MCP Authorization Server**
   - Handles Google OAuth2 flows
   - Issues MCP-capable tokens
   - Validates tokens for all MCP connections

2. **Calendar Sync Service**
   - Polls Google Calendar for changes
   - Pushes updates via MCP streams
   - Handles conflict resolution
   - Manages color coding per family member

3. **AI Service**
   - Processes natural language queries via Gemini
   - Generates UI action suggestions
   - Provides smart scheduling recommendations

4. **Leptos Frontend**
   - MCP-connected components for real-time data
   - Calendar views (day/week/month)
   - Task lists with check-off functionality
   - Chat interface for AI queries
   - Settings for notification preferences

5. **Data Models**
   - FamilyMember (with Google connection status)
   - Event (synced with Google Calendar)
   - Task (recurring, resource-based, check-off capable)
   - Resource (rooms, equipment, etc.)
   - Alert/Notification
   - AIConversation history

## Development Phases

### Phase 1: Foundation & Authentication
- [ ] Initialize Rust workspace with MCP and Leptos
- [ ] Implement mcp_authorization for Google OAuth2
- [ ] Create basic Leptos app skeleton
- [ ] Establish MCP connection between client and server
- [ ] Secure endpoints with MCP tokens

### Phase 2: Calendar Integration
- [ ] Connect to Google Calendar API
- [ ] Implement bidirectional sync (read/write)
- [ ] Create color-coded calendar views
- [ ] Handle timezone conversions
- [ ] Implement conflict detection

### Phase 3: Real-time Dashboard
- [ ] Set up MCP streams for live updates
- [ ] Create reactive Leptos components
- [ ] Implement SSE-like behavior via MCP
- [ ] Test real-time updates across multiple clients

### Phase 4: Task Management System
- [ ] Design task data model (recurring, resources)
- [ ] Implement daily check-off functionality
- [ ] Add resource booking system
- [ ] Create recurring task scheduler
- [ ] Build conflict resolution algorithms

### Phase 5: AI Features
- [ ] Integrate Gemini API
- [ ] Create natural language query interface
- [ ] Implement AI-generated UI suggestions
- [ ] Add smart scheduling recommendations
- [ ] Store conversation history

### Phase 6: Family Coordination Features
- [ ] Implement availability tracking
- [ ] Create shared chore management
- [ ] Add personal goals/habits tracking
- [ ] Build vacation planning tools
- [ ] Implement notification system

### Phase 7: Polish & Testing
- [ ] Exhaustive MCP-first testing
- [ ] Performance optimization
- [ ] Security audit (especially OAuth tokens)
- [ ] Cross-browser compatibility
- [ ] Mobile responsiveness
- [ ] Documentation and examples

## Exhaustive Testing Strategy
### Unit Tests
- MCP authorization flows
- Calendar sync algorithms
- Task recurrence calculations
- Conflict detection logic
- AI prompt processing

### Integration Tests
- End-to-end Google Calendar sync
- Real-time updates via MCP
- AI query to UI suggestion pipeline
- Multi-client synchronization

### MCP-Specific Tests
- Token validation and refresh
- Stream reliability and reconnection
- Message ordering guarantees
- Backpressure handling
- Authentication expiration handling

### Performance Tests
- Concurrent client connections
- Large calendar dataset handling
- Real-time update latency
- WASM bundle size optimization

## Security Considerations
- OAuth2 token storage encryption
- MCP message authentication
- Rate limiting for Google API calls
- Input sanitization for AI queries
- Secure WebSocket/MCP connections
- Regular dependency audits

## Deployment
- Containerized deployment (Docker)
- Environment-based configuration
- Monitoring and logging setup
- Backup strategy for user data
- CI/CD pipeline with automated testing

## Open Source Commitment
- MIT License
- Comprehensive documentation
- Example configurations
- Contribution guidelines
- Regular releases and changelog

## Success Metrics
- User adoption (families actively using)
- Reduction in scheduling conflicts
- Task completion rates
- Engagement with AI features
- System reliability (uptime, latency)
- Community contributions

## Next Immediate Steps
1. Create Rust workspace and Cargo.toml
2. Implement mcp_authorization integration
3. Set up basic Leptos project structure
4. Establish first MCP connection
5. Create Google OAuth2 prototype