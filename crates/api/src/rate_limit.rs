use std::{
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use axum::{
    Extension,
    extract::{Request, State},
    middleware::Next,
    response::Response,
};

use crate::{
    Api,
    problem::{Problem, Result},
};

const PER_MINUTE: u32 = 300;

/// Where a request comes from.
#[derive(Debug, Clone, Copy)]
pub struct ClientAddress(pub IpAddr);

/// Counts requests per network. Each server counts for itself.
#[derive(Clone)]
pub(crate) struct Limiter(moka::sync::Cache<String, Arc<AtomicU32>>);

impl Default for Limiter {
    fn default() -> Self {
        let minute = Duration::from_secs(60);
        Self(
            moka::sync::Cache::builder()
                .max_capacity(100_000)
                .time_to_live(minute)
                .build(),
        )
    }
}

pub(crate) async fn limit(
    State(api): State<Api>,
    Extension(ClientAddress(address)): Extension<ClientAddress>,
    request: Request,
    next: Next,
) -> Result<Response> {
    let count = api
        .limiter
        .0
        .get_with(rustpal_auth::network(address), Arc::default);
    if count.fetch_add(1, Ordering::Relaxed) >= PER_MINUTE {
        return Err(Problem::too_many_requests());
    }
    Ok(next.run(request).await)
}
