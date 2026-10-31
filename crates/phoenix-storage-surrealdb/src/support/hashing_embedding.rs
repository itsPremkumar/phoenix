//! Stable hashing-v1 vectors used by the built-in local retrieval index.

#[derive(Debug, Clone)]
pub struct HashingEmbedding {
    dimensions: usize,
}

impl Default for HashingEmbedding {
    fn default() -> Self {
        Self::new(Self::DEFAULT_DIMENSIONS)
    }
}

impl HashingEmbedding {
    pub const DEFAULT_DIMENSIONS: usize = 384;
    pub fn new(dimensions: usize) -> Self {
        Self {
            dimensions: dimensions.clamp(16, 4096),
        }
    }
    pub fn dimensions(&self) -> usize {
        self.dimensions
    }
    pub fn model_name(&self) -> &'static str {
        "hashing-v1"
    }

    fn hash(token: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in token.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Preserve the existing vector format and normalization exactly.
    pub fn embed_sync(&self, text: &str) -> Vec<f32> {
        let mut vector = vec![0_f32; self.dimensions];
        let lowered = text.to_lowercase();
        let tokens = lowered
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| token.chars().count() >= 2)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut features = tokens.clone();
        for token in &tokens {
            for chunk in token.as_bytes().chunks(3) {
                if chunk.len() == 3 {
                    features.push(String::from_utf8_lossy(chunk).into_owned());
                }
            }
        }
        for token in features {
            let hash = Self::hash(&token);
            let bucket = (hash % self.dimensions as u64) as usize;
            vector[bucket] += if (hash >> 63) & 1 == 1 { -1.0 } else { 1.0 };
        }
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        if norm > 0.0 {
            for value in &mut vector {
                *value /= norm;
            }
        }
        vector
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vectors_are_stable_bounded_and_normalized() {
        let embedder = HashingEmbedding::default();
        assert_eq!(embedder.dimensions(), 384);
        let first = embedder.embed_sync("Phoenix storage memory");
        assert_eq!(first, embedder.embed_sync("Phoenix storage memory"));
        assert!((first.iter().map(|value| value * value).sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(embedder.embed_sync("").iter().all(|value| *value == 0.0));
    }
}
