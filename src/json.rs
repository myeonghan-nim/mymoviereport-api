use axum::Json;
use axum::extract::{FromRequest, Request};

use crate::error::AppError;

/// `Json` with the rejection turned into this API's error body; axum's own is plain text.
pub struct AppJson<T>(pub T);

impl<S, T> FromRequest<S> for AppJson<T>
where
    Json<T>: FromRequest<S>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, AppError> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(_) => Err(AppError::BadRequest(
                "요청 본문이 올바른 JSON 형식이 아닙니다".to_string(),
            )),
        }
    }
}
