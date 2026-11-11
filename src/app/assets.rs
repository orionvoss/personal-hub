//! Assemble static domain catalogs once for both HTTP routes and the offline shell.
use crate::core::{
    http::{StaticAsset, asset_routes, shared_assets},
    storage::Database,
};
use crate::modules::{finance, mail, material, time, vault};
use axum::Router;
use std::sync::Arc;

const GROUPS: &[&[StaticAsset]] = &[
    super::home::ASSETS,
    shared_assets::ASSETS,
    time::page::ASSETS,
    finance::page::ASSETS,
    mail::page::ASSETS,
    material::page::ASSETS,
    vault::page::ASSETS,
];

pub(super) fn files() -> impl Iterator<Item = &'static StaticAsset> {
    GROUPS.iter().flat_map(|group| group.iter())
}

pub(super) fn routes() -> Router<Arc<Database>> {
    GROUPS.iter().fold(Router::new(), |router, group| {
        router.merge(asset_routes(group))
    })
}
