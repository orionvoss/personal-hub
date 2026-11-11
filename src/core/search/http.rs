use super::queries::{select, sequence};
use super::*;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/search", get(search))
        .route("/references", get(reference))
}
async fn search(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Search>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_search_query"))?;
        let limit = q.limit.unwrap_or(20);
        if !(1..=50).contains(&limit)
            || q.q.len() > 256
            || q.q.contains('\0')
            || (q.q.trim().is_empty() && q.kind.is_none())
        {
            return Err(ApiError::bad_request("invalid_search_query"));
        }
        let needle = q.q.trim().to_ascii_lowercase();
        if let Some(kind) = q.kind {
            device.sync_scope.check_entity(kind.as_str())?;
        }
        let kinds = q.kind.map(|k| vec![k]).unwrap_or_else(|| {
            vec![
                Kind::Event,
                Kind::Finance,
                Kind::Mail,
                Kind::Material,
                Kind::Project,
                Kind::Todo,
            ]
        });
        let mut items = vec![];
        for kind in kinds {
            if !device.sync_scope.allows_entity(kind.as_str()) {
                continue;
            }
            let remaining = usize::from(limit) + 1 - items.len();
            if remaining == 0 {
                break;
            }
            items.extend(select(tx, kind, None, &needle, remaining)?);
        }
        let has_more = items.len() > usize::from(limit);
        items.truncate(usize::from(limit));
        Ok(Reply::ok(
            json!({"items":items,"has_more":has_more,"sequence":sequence(tx)?}),
        ))
    })
    .await
}
async fn reference(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Reference>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_reference_query"))?;
        if !valid_id(&q.id) {
            return Err(ApiError::bad_request("invalid_reference_query"));
        }
        let item = select(tx, q.kind, Some(&q.id), "", 1)?.into_iter().next();
        Ok(Reply::ok(json!({"item":item,"sequence":sequence(tx)?})))
    })
    .await
}
