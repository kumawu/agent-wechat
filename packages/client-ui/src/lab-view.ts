/** Display facts for the test page. Ids, cookies, tokens and addresses are dropped. */

const HIDDEN = /wxid|cookie|token|:\/\//i;

export type ShownText = { text: string; hidden: boolean };

export type MomentView = {
  id: string;
  text: ShownText;
  createdAt: number;
  likeCount: number;
  commentCount: number;
  imageCount: number;
  comments: ShownText[];
};

export type SquareRow = {
  index: number;
  liveStatus: number | null;
  onlineCount: number | null;
  hasStreamUrl: boolean | null;
};

export type ProbeKey = { path: string; type: string };

export type ProbeView = {
  kind: string;
  baseRet: number | null;
  transferStatus: number | null;
  jsonRet: number | null;
  hasLiveCookies: boolean;
  keys: ProbeKey[];
};

/** Text safe to put on screen. An id, cookie, token or address is marked hidden. */
export function visibleText(value: unknown): ShownText {
  if (typeof value !== "string") return { text: "", hidden: false };
  const text = value.replace(/\s+/g, " ").trim();
  if (!text) return { text: "", hidden: false };
  if (HIDDEN.test(text)) return { text: "", hidden: true };
  return { text: text.length > 280 ? `${text.slice(0, 280)}…` : text, hidden: false };
}

function keyName(value: unknown): string {
  return typeof value === "string" && /^[A-Za-z0-9_.[\]-]{1,120}$/.test(value) ? value : "";
}

function numberOrNull(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
}

/** One Moments post, without author ids or image addresses. */
export function readMoment(value: unknown): MomentView | null {
  const item = record(value);
  if (!item || typeof item.id !== "string" || !item.id) return null;
  const comments = Array.isArray(item.comments) ? item.comments : [];
  const likes = Array.isArray(item.likes) ? item.likes : [];
  const images = Array.isArray(item.images) ? item.images : [];
  return {
    id: item.id,
    text: visibleText(item.text),
    createdAt: numberOrNull(item.createdAt) ?? 0,
    likeCount: likes.length,
    commentCount: comments.length,
    imageCount: images.length,
    comments: comments.map((comment) => visibleText(record(comment)?.text)),
  };
}

export function readMoments(value: unknown): MomentView[] {
  const page = record(value);
  const items = Array.isArray(page?.items) ? page.items : [];
  return items.flatMap((item) => {
    const moment = readMoment(item);
    return moment ? [moment] : [];
  });
}

/** Square rows from a probe report. Missing numbers stay null. */
export function readSquare(value: unknown): SquareRow[] {
  const report = record(value);
  const items = Array.isArray(report?.squareItems) ? report.squareItems : null;
  if (items) {
    return items.flatMap((item, index) => {
      const row = record(item);
      if (!row) return [];
      return [
        {
          index,
          liveStatus: numberOrNull(row.liveStatus),
          onlineCount: numberOrNull(row.onlineCount),
          hasStreamUrl: typeof row.hasStreamUrl === "boolean" ? row.hasStreamUrl : null,
        },
      ];
    });
  }
  const statuses = Array.isArray(report?.liveStatuses) ? report.liveStatuses : [];
  return statuses.map((status, index) => ({
    index,
    liveStatus: numberOrNull(status),
    onlineCount: null,
    hasStreamUrl: null,
  }));
}

/** Status codes, the cookie flag and key names. Values are not copied. */
export function readProbe(value: unknown): ProbeView | null {
  const report = record(value);
  if (!report || typeof report.kind !== "string") return null;
  const flags = record(report.flags);
  const keys = Array.isArray(report.keys) ? report.keys : [];
  return {
    kind: keyName(report.kind) || "probe",
    baseRet: numberOrNull(report.baseRet),
    transferStatus: numberOrNull(report.transferStatus),
    jsonRet: numberOrNull(report.jsonRet),
    hasLiveCookies: flags?.hasLiveCookies === true,
    keys: keys.flatMap((key) => {
      const item = record(key);
      const path = keyName(item?.path);
      const type = keyName(item?.type);
      return path && type ? [{ path, type }] : [];
    }),
  };
}
