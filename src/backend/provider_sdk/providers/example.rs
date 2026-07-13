//! Copy this file when adding a provider.
//!
//! Registration is a single line in `registry.rs::bundled`.  Keep TLS
//! verification enabled, give every request a timeout, return stable catalog
//! IDs, and only implement `resolve` after an MPV probe accepts direct media.

use std::time::Duration;

use super::{CatalogSource, SourceAnime, SourceDetails, SourceFuture, SourceManifest, source_error};
use crate::backend::stream::ProviderCapability;

#[derive(Clone, Default)]
pub struct ExampleProvider;

impl CatalogSource for ExampleProvider {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "example-provider",
            name: "Example Provider",
            languages: &["pt-BR"],
            capability: ProviderCapability::CatalogOnly,
            priority: 900,
            timeout: Duration::from_secs(8),
        }
    }

    fn search<'a>(&'a self, _query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>> {
        Box::pin(async { Err(source_error("replace with the provider search request")) })
    }

    fn details<'a>(&'a self, _anime: &'a SourceAnime) -> SourceFuture<'a, SourceDetails> {
        Box::pin(async { Err(source_error("replace with the provider episode catalog request")) })
    }
}
