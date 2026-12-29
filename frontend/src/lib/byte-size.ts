/** Format a finite non-negative byte count using the supplied binary units. */
export function formatScaledBytes(value: number, units: readonly string[]): string {
  let scaled = value;
  let unitIndex = 0;
  while (scaled >= 1024 && unitIndex < units.length - 1) {
    scaled /= 1024;
    unitIndex += 1;
  }
  return `${scaled.toFixed(1)} ${units[unitIndex]}`;
}
