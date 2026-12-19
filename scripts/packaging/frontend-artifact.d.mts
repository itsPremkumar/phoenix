/** Resolve and validate a fresh verification artifact directory. */
export function requireFreshVerificationDirectory(root: string, dist: string): string;
/** Write the v2 frontend artifact receipt for a verified build. */
export function recordFrontendArtifact(root: string, dist: string, sourceFingerprint: string): void;
