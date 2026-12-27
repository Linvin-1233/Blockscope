//! Cloudflare Workers adapter for the Blockscope renderer.
//!
//! The worker accepts a `.litematic` body over POST and returns a PNG. A
//! resource pack is loaded from Workers Static Assets when configured; without
//! one it falls back to the built-in color catalog. The render endpoint, CORS
//! origin, and pack path are text bindings (`ENDPOINT`, `ALLOWED_ORIGIN`,
//! `RESOURCE_PACK_PATH`) so deployments can change them without a rebuild.

mod query;
mod render;

use blockscope_core::{LitematicError, LitematicErrorCode};
use blockscope_entity_mesh::ScenePreparationError;
use blockscope_material::{AssetSource, MaterialError, MaterialErrorCode, MaterialSet};
use blockscope_render::RenderError;
use futures_util::StreamExt;
use query::QueryOptions;
use render::{RenderResponse, append_with_limit, prepare_render, render_response};
use serde::Serialize;
use std::cell::RefCell;
use std::rc::Rc;
use worker::{Context, Env, Method, Request, Response, Result, event};

const DEFAULT_ENDPOINT: &str = "/render";
const DEFAULT_PACK_PATH: &str = "/pack.zip";
const HEALTH_ENDPOINT: &str = "/health";
const ASSETS_BINDING: &str = "ASSETS";
const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_PACK_BYTES: usize = 24 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 32 * 1024 * 1024;
const MAX_NBT_BYTES: usize = 64 * 1024 * 1024;
const MAX_TOTAL_VOLUME: u64 = 64_000_000;
const MAX_PIXELS: u64 = 1_048_576;
const MAX_SUPERSAMPLED_PIXELS: u64 = 4_194_304;
const MAX_DIMENSION: u32 = 1024;
const MAX_MESH_QUADS: usize = 200_000;
const MAX_MESH_VERTICES: usize = 800_000;
const MAX_MESH_PAGES: usize = 8_000;

/// Parsed pack state reused by every request in an isolate. Static assets are
/// immutable for a deployment, so a path change replaces the entry.
struct CachedMaterials {
    path: String,
    materials: Rc<MaterialSet>,
}

thread_local! {
    static MATERIAL_CACHE: RefCell<Option<CachedMaterials>> = const { RefCell::new(None) };
}

#[derive(Debug, Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
}

#[derive(Debug)]
struct ApiError {
    status: u16,
    code: String,
    message: String,
    hint: Option<&'static str>,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: 400,
            code: "INVALID_REQUEST".to_string(),
            message: message.into(),
            hint: None,
        }
    }

    fn payload_too_large(message: impl Into<String>) -> Self {
        Self {
            status: 413,
            code: "INPUT_TOO_LARGE".to_string(),
            message: message.into(),
            hint: Some("send a .litematic under 8 MiB"),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: 500,
            code: "INTERNAL_ERROR".to_string(),
            message: message.into(),
            hint: None,
        }
    }

    fn from_litematic(error: LitematicError) -> Self {
        let status = if error.code == LitematicErrorCode::ResourceLimit {
            413
        } else {
            422
        };
        Self {
            status,
            code: error.code.as_str().to_string(),
            message: error.to_string(),
            hint: None,
        }
    }

    fn from_preparation(error: ScenePreparationError) -> Self {
        Self {
            status: match error.code {
                "ASSET_LIMIT"
                | "MESH_LIMIT_EXCEEDED"
                | "PAGE_LIMIT_EXCEEDED"
                | "ENTITY_MESH_LIMIT" => 413,
                "ENTITY_MESH_INTERNAL" => 500,
                _ => 422,
            },
            code: error.code.to_string(),
            message: error.message,
            hint: None,
        }
    }

    fn output_limit(message: impl Into<String>) -> Self {
        Self {
            status: 413,
            code: "OUTPUT_LIMIT_EXCEEDED".to_string(),
            message: message.into(),
            hint: None,
        }
    }

    fn from_render(error: RenderError) -> Self {
        let status = match error.code {
            blockscope_render::RenderErrorCode::InvalidOptions => 400,
            blockscope_render::RenderErrorCode::PngEncodeFailed => 500,
            _ => 422,
        };
        let hint = match error.code {
            blockscope_render::RenderErrorCode::TempStorageFailed => {
                Some("check temporary storage")
            }
            _ => None,
        };
        Self {
            status,
            code: error.code.as_str().to_string(),
            message: error.message,
            hint,
        }
    }

    fn from_material(error: MaterialError) -> Self {
        let status = if error.code == MaterialErrorCode::AssetLimit {
            413
        } else {
            500
        };
        Self {
            status,
            code: error.code.as_str().to_string(),
            message: error.to_string(),
            hint: Some("check the resource pack and its asset limits"),
        }
    }

    fn resource_pack(message: impl Into<String>) -> Self {
        Self {
            status: 503,
            code: "RESOURCE_PACK_UNAVAILABLE".to_string(),
            message: message.into(),
            hint: Some("check the ASSETS binding and RESOURCE_PACK_PATH"),
        }
    }
}

#[event(fetch)]
pub async fn fetch(mut req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let origin = binding(&env, "ALLOWED_ORIGIN", "*");
    if req.method() == Method::Options {
        return preflight(&origin);
    }

    let endpoint = route(&env, "ENDPOINT", DEFAULT_ENDPOINT);
    let path = req.path();

    if path == HEALTH_ENDPOINT {
        if req.method() != Method::Get {
            return method_not_allowed(&origin, "GET");
        }
        return json_response(
            200,
            &serde_json::json!({
                "status": "ok",
                "engine": "blockscope",
                "version": env!("CARGO_PKG_VERSION"),
                "renderEndpoint": endpoint,
                "textures": !binding(&env, "RESOURCE_PACK_PATH", DEFAULT_PACK_PATH).is_empty(),
            }),
            &origin,
        );
    }

    if path != endpoint {
        return json_response(
            404,
            &ErrorBody {
                code: "NOT_FOUND",
                message: format!("no route for {path}"),
                hint: Some("POST a .litematic to the configured render endpoint"),
            },
            &origin,
        );
    }

    if req.method() != Method::Post {
        return method_not_allowed(&origin, "POST");
    }

    let query = match req.query::<QueryOptions>() {
        Ok(query) => query,
        Err(error) => {
            return error_response(
                ApiError::bad_request(format!("invalid query string: {error}")),
                &origin,
            );
        }
    };

    let input = match read_request_body(&mut req).await {
        Ok(input) => input,
        Err(error) => return error_response(error, &origin),
    };

    // Query validation and .litematic parsing do not need the pack, so they run
    // before the asset fetch. A malformed or empty request never touches ASSETS.
    let prepared = match prepare_render(&input, &query) {
        Ok(prepared) => prepared,
        Err(error) => return error_response(error, &origin),
    };

    drop(input);

    let materials = match load_materials(&env).await {
        Ok(materials) => materials,
        Err(error) => return error_response(error, &origin),
    };

    match render_response(prepared, materials.as_deref()) {
        Ok(RenderResponse::Png(png)) => png_response(png, &origin),
        Ok(RenderResponse::Report(report)) => report_response(report, &origin),
        Err(error) => error_response(error, &origin),
    }
}

async fn read_request_body(req: &mut Request) -> std::result::Result<Vec<u8>, ApiError> {
    let declared = req
        .headers()
        .get("content-length")
        .map_err(|error| ApiError::bad_request(format!("invalid content-length: {error}")))?;
    if let Some(length) = declared.and_then(|value| value.parse::<usize>().ok())
        && length > MAX_INPUT_BYTES
    {
        return Err(ApiError::payload_too_large("request body is too large"));
    }

    // Stream instead of req.bytes(): a chunked or under-declared body must not
    // be buffered beyond the cap before it is rejected.
    let mut stream = req
        .stream()
        .map_err(|error| ApiError::bad_request(format!("cannot read request body: {error}")))?;
    let mut input = Vec::with_capacity(64 * 1024);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|error| ApiError::bad_request(format!("cannot read request body: {error}")))?;
        if !append_with_limit(&mut input, &chunk, MAX_INPUT_BYTES) {
            return Err(ApiError::payload_too_large("request body is too large"));
        }
    }
    if input.is_empty() {
        return Err(ApiError::bad_request("request body is empty"));
    }
    Ok(input)
}

async fn load_materials(env: &Env) -> std::result::Result<Option<Rc<MaterialSet>>, ApiError> {
    let path = binding(env, "RESOURCE_PACK_PATH", DEFAULT_PACK_PATH);
    if path.is_empty() {
        return Ok(None);
    }
    if let Some(materials) = cached_materials(&path) {
        return Ok(Some(materials));
    }

    let pack = fetch_resource_pack(env, &path).await?;
    let materials = Rc::new(materials_from_pack(pack)?);
    cache_materials(&path, Rc::clone(&materials));
    Ok(Some(materials))
}

fn cached_materials(path: &str) -> Option<Rc<MaterialSet>> {
    MATERIAL_CACHE.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .filter(|cached| cached.path == path)
            .map(|cached| Rc::clone(&cached.materials))
    })
}

fn cache_materials(path: &str, materials: Rc<MaterialSet>) {
    MATERIAL_CACHE.with(|cache| {
        *cache.borrow_mut() = Some(CachedMaterials {
            path: path.to_string(),
            materials,
        });
    });
}

fn materials_from_pack(pack: Vec<u8>) -> std::result::Result<MaterialSet, ApiError> {
    let mut source = AssetSource::new();
    source
        .add_zip_bytes(pack)
        .map_err(ApiError::from_material)?;
    MaterialSet::open(source).map_err(ApiError::from_material)
}

async fn fetch_resource_pack(env: &Env, path: &str) -> std::result::Result<Vec<u8>, ApiError> {
    let assets = env.assets(ASSETS_BINDING).map_err(|error| {
        ApiError::resource_pack(format!("ASSETS binding is unavailable: {error}"))
    })?;
    // The assets binding ignores the host but still requires an absolute URL.
    let asset_path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let mut response = assets
        .fetch(format!("https://assets.local{asset_path}"), None)
        .await
        .map_err(|error| ApiError::resource_pack(format!("cannot read {path}: {error}")))?;
    if !(200..300).contains(&response.status_code()) {
        return Err(ApiError::resource_pack(format!(
            "{path} returned HTTP {}",
            response.status_code()
        )));
    }

    let mut stream = response
        .stream()
        .map_err(|error| ApiError::resource_pack(format!("cannot read {path}: {error}")))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|error| ApiError::resource_pack(format!("cannot read {path}: {error}")))?;
        if !append_with_limit(&mut bytes, &chunk, MAX_PACK_BYTES) {
            return Err(ApiError {
                status: 413,
                code: "RESOURCE_PACK_TOO_LARGE".to_string(),
                message: format!("resource pack exceeds the {MAX_PACK_BYTES} byte limit"),
                hint: Some("use a resource pack under 24 MiB"),
            });
        }
    }
    Ok(bytes)
}

fn binding(env: &Env, name: &str, default: &str) -> String {
    env.var(name)
        .map(|value| value.to_string())
        .unwrap_or_else(|_| default.to_string())
}

fn route(env: &Env, name: &str, default: &str) -> String {
    let value = binding(env, name, default);
    if value.starts_with('/') && value.len() > 1 && !value.ends_with('/') {
        value
    } else {
        default.to_string()
    }
}

fn preflight(origin: &str) -> Result<Response> {
    let mut response = Response::empty()?.with_status(204);
    let headers = response.headers_mut();
    headers.set("access-control-allow-origin", origin)?;
    headers.set("access-control-allow-methods", "GET, POST, OPTIONS")?;
    headers.set("access-control-allow-headers", "content-type")?;
    headers.set("access-control-max-age", "86400")?;
    Ok(response)
}

fn method_not_allowed(origin: &str, allow: &str) -> Result<Response> {
    let mut response = json_response(
        405,
        &ErrorBody {
            code: "METHOD_NOT_ALLOWED",
            message: format!("method not allowed; use {allow}"),
            hint: None,
        },
        origin,
    )?;
    response.headers_mut().set("allow", allow)?;
    Ok(response)
}

fn json_response(status: u16, body: &impl Serialize, origin: &str) -> Result<Response> {
    let mut response = Response::from_json(body)?.with_status(status);
    response
        .headers_mut()
        .set("access-control-allow-origin", origin)?;
    response.headers_mut().set("cache-control", "no-store")?;
    Ok(response)
}

fn error_response(error: ApiError, origin: &str) -> Result<Response> {
    json_response(
        error.status,
        &ErrorBody {
            code: &error.code,
            message: error.message,
            hint: error.hint,
        },
        origin,
    )
}

fn png_response(png: Vec<u8>, origin: &str) -> Result<Response> {
    let mut response = Response::from_bytes(png)?;
    let headers = response.headers_mut();
    headers.set("content-type", "image/png")?;
    headers.set("access-control-allow-origin", origin)?;
    headers.set(
        "access-control-expose-headers",
        "x-blockscope-render-report",
    )?;
    headers.set(
        "x-blockscope-render-report",
        "POST same input and options with format=report; schema=1",
    )?;
    headers.set("cache-control", "no-store")?;
    Ok(response)
}

fn report_response(report: Vec<u8>, origin: &str) -> Result<Response> {
    let mut response = Response::from_bytes(report)?;
    let headers = response.headers_mut();
    headers.set("content-type", "application/json")?;
    headers.set("access-control-allow-origin", origin)?;
    headers.set("cache-control", "no-store")?;
    Ok(response)
}

#[cfg(test)]
mod tests;
