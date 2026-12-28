//! SSE endpoint for streaming async apply job events with Last-Event-ID replay.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as RoutePath, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use tokio::sync::broadcast::error::RecvError;

use super::super::{ApiError, WebState};
use super::jobs::ApplyJobEvent;

/// SSE heartbeat interval so tunnel intermediaries keep the stream open.
const SSE_PING_SECS: u64 = 15;

pub(crate) async fn job_events(
    State(state): State<Arc<WebState>>,
    RoutePath(job_id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let last_event_id = parse_last_event_id(&headers);
    let Some((snapshot, replay, receiver)) =
        state.apply_jobs.subscribe(&job_id, last_event_id).await
    else {
        return Err(ApiError::not_found(format!(
            "apply job '{job_id}' is not tracked"
        )));
    };
    let replay: VecDeque<ApplyJobEvent> = replay.into();
    let done = snapshot.status.is_terminal() && replay.is_empty();
    let initial = StreamState {
        receiver,
        replay,
        done,
        last_id: last_event_id.unwrap_or(0),
    };
    let stream = stream::unfold(initial, move |mut current| {
        let state = Arc::clone(&state);
        let job_id = job_id.clone();
        async move {
            loop {
                if current.done {
                    return None;
                }
                if let Some(event) = current.replay.pop_front() {
                    current.last_id = event.id;
                    current.done = event.status.is_terminal();
                    return Some((Ok::<Event, Infallible>(sse_event(&event)), current));
                }
                match current.receiver.recv().await {
                    Ok(event) => {
                        current.last_id = event.id;
                        current.done = event.status.is_terminal();
                        return Some((Ok::<Event, Infallible>(sse_event(&event)), current));
                    }
                    Err(RecvError::Lagged(_)) => {
                        let (snapshot, replay, receiver) = state
                            .apply_jobs
                            .subscribe(&job_id, Some(current.last_id))
                            .await?;
                        current.receiver = receiver;
                        current.replay = replay.into();
                        if current.replay.is_empty() && snapshot.status.is_terminal() {
                            return None;
                        }
                    }
                    Err(RecvError::Closed) => return None,
                }
            }
        }
    });
    let sse = Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(SSE_PING_SECS))
            .text("ping"),
    );
    let mut response = sse.into_response();
    let response_headers = response.headers_mut();
    response_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    response_headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(response)
}

struct StreamState {
    receiver: tokio::sync::broadcast::Receiver<ApplyJobEvent>,
    replay: VecDeque<ApplyJobEvent>,
    done: bool,
    last_id: u64,
}

fn sse_event(event: &ApplyJobEvent) -> Event {
    let data = serde_json::to_string(&event.data).unwrap_or_else(|_| String::from("{}"));
    Event::default()
        .id(event.id.to_string())
        .event(event.status.as_str())
        .data(data)
}

fn parse_last_event_id(headers: &HeaderMap) -> Option<u64> {
    headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
}
