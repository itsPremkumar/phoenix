p = "tests/unit/bots-files-client.test.mjs"
s = open(p, encoding="utf-8").read()

old = '''test("file uploads preserve multipart body, CSRF and normalized envelopes", async () => {
  for (const key of ["files", "uploads", "data"]) {
    const f = fixture(() => Response.json({ [key]: [{ filename: "notes.txt", size_bytes: "5", content_type: "text/plain" }] }));
    const file = new File(["hello"], "notes.txt", { type: "text/plain" });
    assert.deepEqual(await f.files.uploadFiles("thread/1", [file]), [{ name: "notes.txt", size: 5, type: "text/plain" }]);
    assertRequest(f.calls[0], "POST", "/api/threads/thread%2F1/uploads");
    assert.equal(f.calls[0].headers.has("Content-Type"), false);
    const uploaded = f.calls[0].body.getAll("files");
    assert.equal(uploaded.length, 1);
    assert.equal(uploaded[0].name, "notes.txt");
    assert.equal(await uploaded[0].text(), "hello");
  }
});'''
new = '''test("file uploads send JSON bodies and normalize envelopes", async () => {
  const file = new File(["hello"], "notes.txt", { type: "text/plain" });
  for (const payload of [
    { filename: "notes.txt", bytes: 5, content_type: "text/plain" }, // bare row
    { files: [{ filename: "notes.txt", bytes: "5", content_type: "text/plain" }] },
  ]) {
    const f = fixture(() => Response.json(payload));
    assert.deepEqual(await f.files.uploadFiles("thread/1", [file]), [{ name: "notes.txt", size: 5, type: "text/plain" }]);
    assertRequest(f.calls[0], "POST", "/api/threads/thread%2F1/uploads");
    assert.equal(f.calls[0].headers.get("Content-Type"), "application/json");
    // The route accepts a JSON object, not multipart FormData.
    const body = JSON.parse(String(f.calls[0].body));
    assert.equal(body.filename, "notes.txt");
    assert.equal(body.content, "hello");
    assert.equal(body.content_type, "text/plain");
  }
});'''
assert old in s, "upload test block not found"
s = s.replace(old, new)

# The error-shaping loop passed [] (zero requests => never rejects) for uploads.
s = s.replace('const args = method === "uploadFiles" ? ["thread", []] : ["thread", "notes.txt"];',
              'const args = method === "uploadFiles" ? ["thread", [new File(["x"], "x.txt", { type: "text/plain" })]] : ["thread", "notes.txt"];')
open(p, "w", encoding="utf-8").write(s)
print("bots-files test updated")
