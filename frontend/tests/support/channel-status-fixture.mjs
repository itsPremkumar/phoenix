const CHANNEL_NAMES = [
  "buzz",
  "dingtalk",
  "discord",
  "feishu",
  "github",
  "signal",
  "slack",
  "telegram",
  "wechat",
  "wecom",
];

/** Shape the Gateway's channel map with only the named platforms active. */
export function channelStatusFixture(activeChannels = []) {
  const active = new Set(activeChannels);
  return {
    service_running: true,
    channels: Object.fromEntries(
      CHANNEL_NAMES.map((name) => [name, { enabled: active.has(name), running: active.has(name) }]),
    ),
  };
}
