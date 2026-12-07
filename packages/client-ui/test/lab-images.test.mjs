import assert from "node:assert/strict";
import test from "node:test";
import { moveDraftImage, readDraftImages } from "../src/lab-images.ts";

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

test("draft images keep order and stop at nine", async () => {
  const moved = moveDraftImage(
    [
      { key: "a", contentType: "image/png", dataBase64: "aa", byteLength: 1 },
      { key: "b", contentType: "image/png", dataBase64: "bb", byteLength: 2 },
    ],
    1,
    -1,
  );
  assert.deepEqual(
    moved.map((image) => image.key),
    ["b", "a"],
  );
  const png = Uint8Array.from(Buffer.from(PNG, "base64"));
  const file = new File([png], "dot.png");
  const text = new File([new Uint8Array([1, 2, 3])], "notes.txt");
  const read = await readDraftImages([file, text], 8);
  assert.equal(read.images.length, 1);
  assert.equal(read.rejected, 1);
  assert.equal(read.images[0].contentType, "image/png");
  assert.equal(read.images[0].byteLength, png.length);
  assert.equal(read.images[0].dataBase64.includes("http"), false);
});
