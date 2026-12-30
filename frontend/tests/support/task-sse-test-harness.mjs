/** Build the metadata and custom task frames shared by reducer contract tests. */
export function createTaskSseHarness({ createSseState, reduceSse }) {
  let sequence = 0;
  const open = { event: "metadata", data: { run_id: "run-1" } };
  const taskFrame = (data) => ({
    event: "custom",
    id: nextEventId(),
    data: { run_id: "run-1", ...data },
  });
  const run = (frames) =>
    frames.reduce((state, frame) => reduceSse(state, frame), createSseState());

  const nextEventId = () => String(++sequence);

  return { nextEventId, open, run, taskFrame };
}
