use crate::error::{Result, SwarmError};
use crate::types::*;

pub fn next_fence(prev: FencingToken) -> FencingToken {
    prev.next()
}

pub fn check_fence(required: FencingToken, provided: FencingToken) -> Result<()> {
    if provided < required {
        return Err(SwarmError::FenceConflict(
            "lease".to_string(),
            required.as_u64(),
            provided.as_u64(),
        ));
    }
    Ok(())
}
