/** What one precompression pass wrote, skipped or removed. */
export interface PrecompressSummary {
  sources: number;
  small: number;
  written: { br: number; gz: number };
  current: { br: number; gz: number };
  incompressible: { br: number; gz: number };
  removed: number;
  bytes: { before: number; br: number; gz: number };
}
/** Write .br/.gz siblings for the compressible assets under `directory`. */
export function precompressDirectory(directory: string): PrecompressSummary;
