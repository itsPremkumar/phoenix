/** Record calls made through a controllable HTTP stub and return a fixed answer. */
export function createHttpAnswerHarness(setHttpHandler) {
  const calls = [];

  function serve(answer) {
    calls.length = 0;
    setHttpHandler((path, method) => {
      calls.push({ path, method });
      if (answer instanceof Error) throw answer;
      return answer;
    });
  }

  return { calls, serve };
}

/** Record full request arguments while a test supplies dynamic handler results. */
export function createHttpHandlerHarness(setHttpHandler) {
  const calls = [];

  function respond(handler) {
    calls.length = 0;
    setHttpHandler((path, method, payload, timeoutMs) => {
      calls.push({ path, method, payload, timeoutMs });
      return handler(path, method, payload);
    });
  }

  return { calls, respond };
}
