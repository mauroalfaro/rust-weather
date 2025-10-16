use std::net::SocketAddr;

use axum::{extract::Query, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use dotenvy::dotenv;
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value as JsonValue;
use std::env;
use thiserror::Error;
use tracing::{error, info};

#[derive(Clone)]
struct AppState {
    api_key: String,
    client: reqwest::Client,
}

#[derive(Debug, Error)]
enum ApiError {
    #[error("missing API key; set OPENWEATHER_API_KEY")] 
    MissingKey,
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("upstream error")] 
    Upstream,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let (status, msg) = match &self {
            ApiError::MissingKey => (StatusCode::INTERNAL_SERVER_ERROR, self.to_string()),
            ApiError::BadRequest(_) => (StatusCode::BAD_REQUEST, self.to_string()),
            ApiError::NotFound(_) => (StatusCode::NOT_FOUND, self.to_string()),
            ApiError::Upstream => (StatusCode::BAD_GATEWAY, self.to_string()),
        };
        let body = serde_json::json!({"error": msg});
        (status, Json(body)).into_response()
    }
}

#[derive(Deserialize, Debug)]
struct CityParams {
    city: String,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    country: Option<String>,
    #[serde(default = "default_units")] 
    units: String, // metric | imperial | standard
}

#[derive(Deserialize, Debug)]
struct StateParams {
    state: String,
    country: String,
    #[serde(default = "default_units")] 
    units: String,
}

#[derive(Deserialize, Debug)]
struct CountryParams {
    country: String, // name or ISO-3166 code
    #[serde(default = "default_units")] 
    units: String,
}

#[derive(Deserialize, Debug)]
struct CoordsParams {
    lat: f64,
    lon: f64,
    #[serde(default = "default_units")] 
    units: String,
}

fn default_units() -> String { "metric".to_string() }

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenv().ok();
    setup_tracing();

    let api_key = env::var("OPENWEATHER_API_KEY").map_err(|_| ApiError::MissingKey)?;
    let state = AppState { api_key, client: reqwest::Client::new() };

    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/weather/city", get(by_city))
        .route("/weather/state", get(by_state))
        .route("/weather/country", get(by_country))
        .route("/weather/coords", get(by_coords))
        .with_state(state);

    let addr: SocketAddr = (
        [0, 0, 0, 0],
        env::var("PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(3000),
    ).into();
    info!("listening on http://{}", addr);
    axum::Server::bind(&addr).serve(app.into_make_service()).await?;
    Ok(())
}

fn setup_tracing() {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| "info,axum=info".to_string());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .without_time()
        .init();
}

async fn by_city(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(params): Query<CityParams>,
) -> Result<Json<JsonValue>, ApiError> {
    let mut q = params.city.clone();
    if let Some(s) = params.state.as_ref() {
        if !s.is_empty() { q.push_str(&format!(",{}", s)); }
    }
    if let Some(c) = params.country.as_ref() {
        if !c.is_empty() { q.push_str(&format!(",{}", c)); }
    }

    let loc = geocode_first(&state, &q).await?;
    let json = current_weather(&state, loc.lat, loc.lon, &params.units).await?;
    Ok(Json(json))
}

async fn by_state(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(params): Query<StateParams>,
) -> Result<Json<JsonValue>, ApiError> {
    let q = format!("{},{}", params.state, params.country);
    let loc = geocode_first(&state, &q).await?;
    let json = current_weather(&state, loc.lat, loc.lon, &params.units).await?;
    Ok(Json(json))
}

async fn by_country(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(params): Query<CountryParams>,
) -> Result<Json<JsonValue>, ApiError> {
    // Best-effort: geocode country center via name or ISO code
    let loc = geocode_first(&state, &params.country).await?;
    let json = current_weather(&state, loc.lat, loc.lon, &params.units).await?;
    Ok(Json(json))
}

async fn by_coords(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(params): Query<CoordsParams>,
) -> Result<Json<JsonValue>, ApiError> {
    let json = current_weather(&state, params.lat, params.lon, &params.units).await?;
    Ok(Json(json))
}

#[derive(Deserialize, Debug)]
struct GeoItem {
    lat: f64,
    lon: f64,
}

async fn geocode_first(state: &AppState, q: &str) -> Result<GeoItem, ApiError> {
    let mut url = Url::parse("https://api.openweathermap.org/geo/1.0/direct")
        .map_err(|_| ApiError::BadRequest("invalid geocode url".into()))?;
    {
        let mut qp = url.query_pairs_mut();
        qp.append_pair("q", q);
        qp.append_pair("limit", "1");
        qp.append_pair("appid", &state.api_key);
    }
    let resp = state
        .client
        .get(url)
        .send()
        .await
        .map_err(|e| {
            error!("geocode error: {}", e);
            ApiError::Upstream
        })?;
    if !resp.status().is_success() {
        error!("geocode upstream status {}", resp.status());
        return Err(ApiError::Upstream);
    }
    let items: Vec<GeoItem> = resp
        .json()
        .await
        .map_err(|e| { error!("geocode decode error: {}", e); ApiError::Upstream })?;
    items.into_iter().next().ok_or_else(|| ApiError::NotFound("location not found".into()))
}

async fn current_weather(
    state: &AppState,
    lat: f64,
    lon: f64,
    units: &str,
) -> Result<JsonValue, ApiError> {
    let mut url = Url::parse("https://api.openweathermap.org/data/2.5/weather")
        .map_err(|_| ApiError::BadRequest("invalid weather url".into()))?;
    {
        let mut qp = url.query_pairs_mut();
        qp.append_pair("lat", &lat.to_string());
        qp.append_pair("lon", &lon.to_string());
        qp.append_pair("units", units);
        qp.append_pair("appid", &state.api_key);
    }
    let resp = state
        .client
        .get(url)
        .send()
        .await
        .map_err(|e| { error!("weather error: {}", e); ApiError::Upstream })?;
    if !resp.status().is_success() {
        error!("weather upstream status {}", resp.status());
        return Err(ApiError::Upstream);
    }
    let json: JsonValue = resp
        .json()
        .await
        .map_err(|e| { error!("weather decode error: {}", e); ApiError::Upstream })?;
    Ok(json)
}

