import test from "node:test";
import assert from "node:assert/strict";
import { readMoments, readProbe, readSquare, visibleText } from "../src/lab-view.ts";

test("moments text hides ids, cookies and addresses", () => {
  assert.deepEqual(visibleText("hello"), { text: "hello", hidden: false });
  assert.equal(visibleText("see wxid_abc").hidden, true);
  assert.equal(visibleText("https://example.test/a").hidden, true);
  assert.equal(visibleText("live_cookies=abc").hidden, true);
  const page = readMoments({
    items: [
      {
        id: "m0000000000000001",
        authorId: "wxid_secret",
        text: "a walk",
        images: [{ id: "i1", url: "https://example.test/a" }],
        likes: [{ userId: "wxid_secret" }],
        comments: [{ userId: "wxid_secret", text: "nice" }, { text: "token pasted" }],
        createdAt: 1700000000,
      },
    ],
  });
  assert.equal(page.length, 1);
  assert.equal(page[0].text.text, "a walk");
  assert.equal(page[0].imageCount, 1);
  assert.equal(page[0].likeCount, 1);
  assert.deepEqual(
    page[0].comments.map((comment) => comment.hidden),
    [false, true],
  );
  assert.equal(JSON.stringify(page).includes("wxid_secret"), false);
  assert.equal(JSON.stringify(page).includes("example.test"), false);
});

test("a square row keeps numbers and a stream flag, not an address", () => {
  const rows = readSquare({
    squareItems: [{ liveStatus: 2, onlineCount: 18, hasStreamUrl: true, streamUrl: "https://secret.example/a" }],
  });
  assert.deepEqual(rows, [{ index: 0, liveStatus: 2, onlineCount: 18, hasStreamUrl: true }]);
  const fallback = readSquare({ liveStatuses: [1, null] });
  assert.equal(fallback[1].liveStatus, null);
  assert.equal(fallback[1].hasStreamUrl, null);
});

test("a probe view lists key names and the cookie flag without values", () => {
  const probe = readProbe({
    kind: "live-join",
    baseRet: 0,
    transferStatus: 0,
    jsonRet: 0,
    flags: { hasLiveCookies: true },
    keys: [
      { path: "live_cookies", type: "base64", byteLength: 12 },
      { path: "https://secret.example/a", type: "string" },
    ],
  });
  assert.equal(probe.hasLiveCookies, true);
  assert.deepEqual(probe.keys, [{ path: "live_cookies", type: "base64" }]);
  assert.equal(JSON.stringify(probe).includes("secret.example"), false);
});
