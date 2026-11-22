/**
 * Product endpoint defaults, injected by Vite from `config/endpoints.json`.
 *
 * Ports and derived URLs are never hardcoded in components. During tests and
 * other contexts where the Vite `define` is absent, the documented product
 * defaults are used as a fallback.
 */

export interface EndpointsConfig {
  host: string;
  phoenix: number;
  dev_ui: number;
  surreal: number;
  ollama: number;
  lm_studio: number;
  vllm: number;
  peer_hints: number;
  otlp: number;
}

const FALLBACK: EndpointsConfig = {
  host: "127.0.0.1",
  phoenix: 8181,
  dev_ui: 3000,
  surreal: 8000,
  ollama: 11434,
  lm_studio: 1234,
  vllm: 8000,
  peer_hints: 8001,
  otlp: 4318,
};

declare const __PHOENIX_ENDPOINTS__: EndpointsConfig | undefined;

export const endpoints: EndpointsConfig =
  typeof __PHOENIX_ENDPOINTS__ !== "undefined" ? __PHOENIX_ENDPOINTS__ : FALLBACK;

export const phoenixBaseUrl = (): string => `http://${endpoints.host}:${endpoints.phoenix}`;
export const devUiUrl = (): string => `http://${endpoints.host}:${endpoints.dev_ui}`;
export const ollamaOriginUrl = (): string => `http://${endpoints.host}:${endpoints.ollama}`;
export const ollamaBaseUrl = (): string => `${ollamaOriginUrl()}/v1`;
export const lmStudioBaseUrl = (): string => `http://${endpoints.host}:${endpoints.lm_studio}/v1`;
export const vllmBaseUrl = (): string => `http://${endpoints.host}:${endpoints.vllm}/v1`;
