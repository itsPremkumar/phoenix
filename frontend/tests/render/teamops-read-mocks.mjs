const READ_METHODS = [
  "listGroups",
  "listWorkers",
  "listSwarms",
  "listJobs",
  "executiveDigest",
  "companyKpis",
  "orgChart",
  "fleetHealth",
  "killSwitchState",
  "orgEvents",
];

export function createTeamOpsReadMocks(createMock) {
  return Object.fromEntries(READ_METHODS.map((name) => [name, createMock()]));
}
