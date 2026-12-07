/** One local image chosen for a test post. The bytes stay in the request body only. */
export type DraftImage = {
  key: string;
  contentType: string;
  dataBase64: string;
  byteLength: number;
};

const MAX_IMAGES = 9;
const MAX_BYTES = 1024 * 1024;

function contentType(bytes: Uint8Array): string | null {
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "image/jpeg";
  if (bytes.length >= 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) return "image/png";
  const webp =
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50;
  if (webp) return "image/webp";
  return null;
}

function encode(bytes: Uint8Array): string {
  let text = "";
  for (const byte of bytes) text += String.fromCharCode(byte);
  return btoa(text);
}

/** Read files that fit the post rules. Extra or unreadable files are counted, not kept. */
export async function readDraftImages(files: Iterable<File>, already: number): Promise<{ images: DraftImage[]; rejected: number }> {
  const images: DraftImage[] = [];
  let rejected = 0;
  for (const file of files) {
    if (already + images.length >= MAX_IMAGES || file.size === 0 || file.size > MAX_BYTES) {
      rejected += 1;
      continue;
    }
    const bytes = new Uint8Array(await file.arrayBuffer());
    const type = contentType(bytes);
    if (!type) {
      rejected += 1;
      continue;
    }
    images.push({ key: crypto.randomUUID(), contentType: type, dataBase64: encode(bytes), byteLength: bytes.length });
  }
  return { images, rejected };
}

/** Move one image earlier or later. The list stays in publish order. */
export function moveDraftImage(images: DraftImage[], index: number, direction: -1 | 1): DraftImage[] {
  const next = index + direction;
  if (index < 0 || next < 0 || index >= images.length || next >= images.length) return images;
  const copy = images.slice();
  const [item] = copy.splice(index, 1);
  if (!item) return images;
  copy.splice(next, 0, item);
  return copy;
}
