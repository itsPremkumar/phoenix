import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const clientSourceNames = [
  "inbox",
  "comm",
  "group-activity",
  "group-rooms",
  "api-envelope",
  "stable-hash",
];

export class FakeApiError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

/** Load the shared inbox and DM-thread clients with isolated HTTP responses. */
export function createMessageClientTestContext(metaUrl) {
  const compiled = new Map(
    clientSourceNames.map((name) => [
      name,
      ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, metaUrl), "utf8"), {
        compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
      }).outputText,
    ]),
  );
  const stableHash = instantiate("stable-hash", () => {
    throw new Error("stable-hash has no dependencies");
  });
  const envelope = instantiate("api-envelope", () => {
    throw new Error("api-envelope has no dependencies");
  });
  const groupActivity = instantiate("group-activity", (dependency) => {
    if (dependency === "./api-envelope") return envelope;
    throw new Error(`Unexpected dependency: ${dependency}`);
  });

  function createInboxClient(responder) {
    const calls = [];
    const bodies = [];
    const inbox = instantiateRuntime("inbox", (dependency) => {
      if (dependency === "./http") return httpStub(calls, bodies, responder);
      if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
      throw new Error(`Unexpected dependency: ${dependency}`);
    });
    return { inbox, calls, bodies };
  }

  function createGroupRoomsClient(http) {
    return instantiate("group-rooms", (dependency) => {
      if (dependency === "./http") return http;
      throw new Error(`Unexpected dependency: ${dependency}`);
    });
  }

  function createCommClient({
    roster = [],
    mailbox = async () => [],
    http = httpStub([], [], () => ({})),
    groupRooms = { listGroupRooms: async () => [] },
  }) {
    const inbox = {
      __esModule: true,
      fetchRoster: async () => roster,
      fetchInbox: async (threadId, agentName) => mailbox(threadId, agentName),
      registerRosterAgent: async () => {},
    };
    const comm = instantiateRuntime("comm", (dependency) => {
      if (dependency === "./inbox") return inbox;
      if (dependency === "./group-activity") return groupActivity;
      if (dependency === "./http") return http;
      if (dependency === "./group-rooms") return groupRooms;
      if (dependency === "./preferences") {
        return { listReadCursors: async () => ({}), saveReadCursor: async () => {} };
      }
      if (dependency === "./sse-channel") return { subscribeSseChannel: () => () => {} };
      if (dependency === "./api-envelope") return envelope;
      if (dependency === "./stable-hash") return stableHash;
      throw new Error(`Unexpected dependency: ${dependency}`);
    });
    return { comm };
  }

  return { createCommClient, createGroupRoomsClient, createInboxClient };

  function instantiate(name, resolveDependency) {
    const exports = {};
    new Function("exports", "require", compiled.get(name))(exports, resolveDependency);
    return exports;
  }

  function instantiateRuntime(name, resolveDependency) {
    const exports = {};
    new Function("exports", "require", "process", "console", compiled.get(name))(
      exports,
      resolveDependency,
      { env: {} },
      { error: () => {} },
    );
    return exports;
  }
}

/** Record the frontend HTTP surface while returning each test's response. */
export function httpStub(calls, bodies, responder) {
  return {
    __esModule: true,
    ApiError: FakeApiError,
    errMsg: (error) => error?.message || "failed",
    get: async (path) => {
      calls.push(`GET ${path}`);
      return responder(path, undefined);
    },
    send: async (path, method, payload) => {
      calls.push(`${method} ${path}`);
      bodies.push(payload);
      return responder(path, payload);
    },
    asList: (body, keys) => {
      if (Array.isArray(body)) return body;
      for (const key of keys) {
        if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
      }
      return [];
    },
    pick: (object, keys, fallback) => {
      if (object && typeof object === "object") {
        for (const key of keys) {
          if (object[key] !== undefined && object[key] !== null) return object[key];
        }
      }
      return fallback;
    },
  };
}
