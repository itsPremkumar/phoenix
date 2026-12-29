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
