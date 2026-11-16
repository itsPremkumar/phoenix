use derive_builder::Builder;

use crate::{indexing::EmbeddedField, querying};

use super::{DEFAULT_TOP_K, DEFAULT_TOP_N, SearchFilter};

#[derive(Debug, Clone, Builder)]
#[builder(setter(into))]
pub struct HybridSearch<FILTER: SearchFilter = ()> {
    #[builder(default)]
    top_k: u64,
    #[builder(default)]
    top_n: u64,

    #[builder(default)]
    dense_vector_field: EmbeddedField,

    #[builder(default)]
    sparse_vector_field: EmbeddedField,

    #[builder(default)]
    filter: Option<FILTER>,
}

impl<FILTER: SearchFilter> querying::SearchStrategy for HybridSearch<FILTER> {}

impl<FILTER: SearchFilter> Default for HybridSearch<FILTER> {
    fn default() -> Self {
        Self {
            top_k: DEFAULT_TOP_K,
            top_n: DEFAULT_TOP_N,
            dense_vector_field: EmbeddedField::Combined,
            sparse_vector_field: EmbeddedField::Combined,
            filter: None,
        }
    }
}

impl<FILTER: SearchFilter> HybridSearch<FILTER> {
    pub fn from_filter(filter: FILTER) -> Self {
        Self {
            filter: Some(filter),
            ..Default::default()
        }
    }

    pub fn with_filter<NEWFILTER: SearchFilter>(
        self,
        filter: NEWFILTER,
    ) -> HybridSearch<NEWFILTER> {
        HybridSearch {
            top_k: self.top_k,
            top_n: self.top_n,
            dense_vector_field: self.dense_vector_field,
            sparse_vector_field: self.sparse_vector_field,
            filter: Some(filter),
        }
    }

    pub fn with_top_k(&mut self, top_k: u64) -> &mut Self {
        self.top_k = top_k;
        self
    }
    pub fn top_k(&self) -> u64 {
        self.top_k
    }
    pub fn with_top_n(&mut self, top_n: u64) -> &mut Self {
        self.top_n = top_n;
        self
    }
    pub fn top_n(&self) -> u64 {
        self.top_n
    }
    pub fn with_dense_vector_field(
        &mut self,
        dense_vector_field: impl Into<EmbeddedField>,
    ) -> &mut Self {
        self.dense_vector_field = dense_vector_field.into();
        self
    }

    pub fn dense_vector_field(&self) -> &EmbeddedField {
        &self.dense_vector_field
    }
    pub fn with_sparse_vector_field(
        &mut self,
        sparse_vector_field: impl Into<EmbeddedField>,
    ) -> &mut Self {
        self.sparse_vector_field = sparse_vector_field.into();
        self
    }

    pub fn sparse_vector_field(&self) -> &EmbeddedField {
        &self.sparse_vector_field
    }

    pub fn filter(&self) -> Option<&FILTER> {
        self.filter.as_ref()
    }
}
