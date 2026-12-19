/**
 * Capability probe for the bundled QR decoder, kept free of the decoder itself.
 *
 * `PeerConnectPanel` asks "can this build scan?" on first paint. Importing that
 * answer from `qr-decode.ts` would pull jsqr into the PeerNetwork section chunk
 * even though the actual decode paths are lazy, so the probe lives alone here.
 * `qr-decode.ts` re-exports it for existing callers.
 */
export function canDecodeQr(): boolean {
  return true;
}
