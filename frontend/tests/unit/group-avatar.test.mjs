// group-avatar.test.mjs — the group picture is DERIVED, deterministic and
// honestly labelled.
//
// There is no server-side group picture, so this module turns the room name into
// a glyph. The properties worth pinning are the ones that stop it from being read
// as a stored setting or as one of the group's members.
import test from "node:test";
import assert from "node:assert/strict";
import { instantiateCommonJsFile } from "../support/transitive-import-stubs.mjs";

// The derivation under test is the SHIPPED source, not a pinned copy. Its
// shared hash import below is also loaded from the real source file.
const hashExports = instantiateCommonJsFile("../../src/lib/stable-hash.ts", import.meta.url);
const { groupAvatarEmoji, GROUP_AVATAR_GLYPHS, GROUP_AVATAR_GENERATED_TITLE } =
  instantiateCommonJsFile("../../src/lib/group-avatar.ts", import.meta.url, {
    "./stable-hash": hashExports,
  });
const { rollingHash31 } = hashExports;

test("rollingHash31 preserves the stable 31-based string hash", () => {
  assert.equal(rollingHash31(""), 0);
  assert.equal(rollingHash31("a"), 97);
  assert.equal(rollingHash31("abc"), 96354);
});

test("the same room name always yields the same picture", () => {
  for (const name of ["release-train", "platform-incidents", "brand-refresh"]) {
    assert.equal(
      groupAvatarEmoji(name),
      groupAvatarEmoji(name),
      `${name} must be stable across calls`,
    );
  }
});

test("every drawn picture comes from the palette", () => {
  const names = ["a", "release-train", "platform-incidents", "sample", "ops"];
  for (const name of names) {
    assert.ok(
      GROUP_AVATAR_GLYPHS.includes(groupAvatarEmoji(name)),
      `${name} produced a glyph outside the palette`,
    );
  }
});

test("different rooms do not all collapse to one picture", () => {
  // A palette that always returned the same glyph would be a decoration, not a
  // way to tell rooms apart.
  const drawn = new Set(
    ["release-train", "platform-incidents", "brand-refresh", "sample", "ops"].map(
      (n) => groupAvatarEmoji(n),
    ),
  );
  assert.ok(drawn.size > 1, "every room drew the same picture");
});

test("a nameless room gets no picture rather than a fabricated one", () => {
  // "" has no identity to derive from; drawing a glyph anyway would look chosen
  // but stand for nothing, so the caller keeps its generic group icon.
  assert.equal(groupAvatarEmoji(""), null);
  assert.equal(groupAvatarEmoji("   "), null);
  assert.equal(groupAvatarEmoji(null), null);
  assert.equal(groupAvatarEmoji(undefined), null);
});

test("whitespace does not change which picture a room gets", () => {
  assert.equal(
    groupAvatarEmoji("release-train"),
    groupAvatarEmoji(" release-train "),
  );
});

test("the palette stays away from people emoji", () => {
  // Agent profile pictures are people/object glyphs; a group picture that looked
  // like a member's face would be a claim the surface cannot support.
  const peopleish = ["👨", "👩", "👨‍💻", "👩‍💻", "🧑", "👤", "🙂"];
  for (const glyph of GROUP_AVATAR_GLYPHS) {
    assert.ok(
      !peopleish.includes(glyph),
      `${glyph} reads as a person, which a group picture must not`,
    );
  }
});

test("the palette glyphs are distinct", () => {
  assert.equal(
    new Set(GROUP_AVATAR_GLYPHS).size,
    GROUP_AVATAR_GLYPHS.length,
    "a repeated glyph would shrink the palette without meaning",
  );
});

test("the generated picture is labelled as generated", () => {
  // A generated picture must never read as one somebody chose.
  assert.match(GROUP_AVATAR_GENERATED_TITLE, /generated from the room name/i);
  assert.match(GROUP_AVATAR_GENERATED_TITLE, /no picture has been set/i);
});
