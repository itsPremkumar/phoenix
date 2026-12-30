import { controllableHttpStubUrl, moduleUrl } from "./test-modules.mjs";

/** Load the real TeamOps client with its shared controllable transport stub. */
export async function createTeamopsTestClient() {
  const httpUrl = controllableHttpStubUrl();
  const teamops = await import(
    moduleUrl("teamops", {
      stubs: {
        "./http": httpUrl,
        "./api-envelope": moduleUrl("api-envelope"),
        "./group-rooms": moduleUrl("group-rooms", { stubs: { "./http": httpUrl } }),
      },
    })
  );
  const { setHttpHandler } = await import(httpUrl);

  return { setHttpHandler, teamops };
}
