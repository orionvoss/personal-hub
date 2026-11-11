//! One isolated HTTP peer for the pinned Graph/cloud-mail protocol paths.
//! Compiled only into tests; all accounts, credentials and messages are synthetic.
mod cloud;
mod gmail;
mod graph;
mod http;
mod peer;

pub(crate) use cloud::CLOUD_PASSWORD;
pub(crate) use gmail::GMAIL_ATTACHMENT;
pub(crate) use graph::{GRAPH_ATTACHMENT, GRAPH_MIME};
pub(crate) use peer::MailProvider;

use http::{Request, Response, fail};
use peer::State;
use serde_json::Value;
use std::collections::BTreeMap;

fn dispatch(origin: &str, state: &mut State, request: Request) -> Option<Response> {
    let path = request.url.path().to_owned();
    let query: BTreeMap<String, String> = request
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let body: Value = serde_json::from_slice(&request.bytes).unwrap_or(Value::Null);
    if path == "/common/oauth2/v2.0/authorize"
        || (path == "/common/oauth2/v2.0/token" && request.method == "POST")
        || path.starts_with("/v1.0/")
    {
        graph::dispatch(origin, state, request, path, query, body)
    } else if path.starts_with("/gmail/v1/") || path == "/o/oauth2/v2/auth" || path == "/token" {
        gmail::dispatch(state, request, path, query, body)
    } else if path.starts_with("/api/") {
        cloud::dispatch(state, request, path, query, body)
    } else {
        fail(state, "unexpected provider path")
    }
}
