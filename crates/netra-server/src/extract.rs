//! Request extractors that turn framework rejections into RFC 9457 errors.

use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::error::{ApiError, FieldError};

/// JSON body extractor. Unknown fields are rejected by `#[serde(deny_unknown_fields)]`
/// on request types, which blocks attempts to smuggle fields such as `role`.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(JsonRejection::MissingJsonContentType(_)) => Err(ApiError::UnsupportedMediaType),
            Err(JsonRejection::JsonSyntaxError(_)) => {
                Err(ApiError::BadRequest("Malformed JSON body."))
            }
            Err(JsonRejection::JsonDataError(err)) => {
                // serde "invalid type/value" messages can echo the submitted value
                // (possibly a password), so only field-name messages pass through.
                let text = err.body_text();
                let message = ["unknown field", "missing field"]
                    .iter()
                    .find_map(|needle| text.find(needle).map(|i| text[i..].to_owned()))
                    .unwrap_or_else(|| "A field has an invalid type or value.".to_owned());
                Err(ApiError::Validation(vec![FieldError::new(
                    "body",
                    "invalid_structure",
                    message,
                )]))
            }
            Err(_) => Err(ApiError::BadRequest("Could not read the request body.")),
        }
    }
}

/// A UUID path parameter. Malformed identifiers yield `400`.
pub struct IdPath(pub Uuid);

impl<S: Send + Sync> FromRequestParts<S> for IdPath {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Path::<Uuid>::from_request_parts(parts, state).await {
            Ok(axum::extract::Path(id)) => Ok(Self(id)),
            Err(PathRejection::FailedToDeserializePathParams(_)) => {
                Err(ApiError::BadRequest("Malformed identifier."))
            }
            Err(_) => Err(ApiError::BadRequest("Malformed path.")),
        }
    }
}

/// Several path parameters (e.g. `(Uuid, Uuid)`). Malformed identifiers yield `400`.
pub struct PathIds<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Send> FromRequestParts<S> for PathIds<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Path::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Path(v)) => Ok(Self(v)),
            Err(PathRejection::FailedToDeserializePathParams(_)) => {
                Err(ApiError::BadRequest("Malformed identifier."))
            }
            Err(_) => Err(ApiError::BadRequest("Malformed path.")),
        }
    }
}

/// Query-string extractor. Unknown parameters are rejected by `deny_unknown_fields`; values are
/// never echoed back in errors.
pub struct ApiQuery<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(v)) => Ok(Self(v)),
            Err(_) => Err(ApiError::validation(
                "query",
                "invalid",
                "One or more query parameters are invalid or unknown.",
            )),
        }
    }
}
