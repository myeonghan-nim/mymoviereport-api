use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::AppError;

#[derive(Serialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: i64,
    pub per_page: i64,
    pub total: i64,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, page: i64, per_page: i64, total: i64) -> Self {
        Self {
            items,
            page,
            per_page,
            total,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    /// 쪽 번호. 1부터 시작하고 기본값은 1입니다.
    pub page: Option<i64>,
}

/// The page number, 1 when absent. Query structs with other fields call this on their
/// own `page` field; `serde(flatten)` cannot be used because it breaks number parsing
/// in query strings.
pub fn page_number(page: Option<i64>) -> Result<i64, AppError> {
    match page.unwrap_or(1) {
        page if page >= 1 => Ok(page),
        _ => Err(AppError::Validation(
            "쪽 번호는 1 이상이어야 합니다".to_string(),
        )),
    }
}

/// Saturates so that an absurd page number is an empty page and not an overflow.
pub fn offset(page: i64, per_page: i64) -> i64 {
    (page - 1).saturating_mul(per_page)
}
