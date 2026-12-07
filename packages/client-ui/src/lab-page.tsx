import { useCallback, useEffect, useState } from "react";
import { NativeApiError, type NativeWeChatClient } from "@agent-wechat/shared";
import { t } from "./i18n.ts";
import { moveDraftImage, readDraftImages, type DraftImage } from "./lab-images.ts";
import { readMoments, readProbe, readSquare, type MomentView, type ProbeView, type SquareRow } from "./lab-view.ts";

type Confirm = { prompt: string; run: () => Promise<void> };

const accountPath = (account: string, path: string) => `v1/accounts/${encodeURIComponent(account)}/${path}`;

function failureCode(error: unknown): string {
  if (error instanceof NativeApiError && /^[a-z0-9_]{1,80}$/.test(error.code)) return error.code;
  return "request_failed";
}

async function readJson<T>(client: NativeWeChatClient, path: string, init?: RequestInit): Promise<T> {
  return client.request<T>(path, init);
}

/** Experimental Moments and Channels live controls. Secrets stay off the page. */
export function LabPage({ client, account }: { client: NativeWeChatClient; account: string }) {
  const [writes, setWrites] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [moments, setMoments] = useState<MomentView[]>([]);
  const [detailId, setDetailId] = useState<string | null>(null);
  const [postText, setPostText] = useState("");
  const [postImages, setPostImages] = useState<DraftImage[]>([]);
  const [commentText, setCommentText] = useState("");
  const [square, setSquare] = useState<SquareRow[]>([]);
  const [picked, setPicked] = useState<number | null>(null);
  const [likeCount, setLikeCount] = useState(1);
  const [probe, setProbe] = useState<ProbeView | null>(null);

  const run = useCallback(async (work: () => Promise<void>) => {
    setBusy(true);
    setNote("");
    try {
      await work();
    } catch (error) {
      setNote(t("lab.failed", { code: failureCode(error) }));
    } finally {
      setBusy(false);
    }
  }, []);

  const loadMoments = useCallback(async () => {
    const page = await readJson<unknown>(client, accountPath(account, "moments"));
    setMoments(readMoments(page));
  }, [account, client]);

  useEffect(() => {
    let cancelled = false;
    setBusy(true);
    void loadMoments()
      .catch((error: unknown) => {
        if (!cancelled) setNote(t("lab.failed", { code: failureCode(error) }));
      })
      .finally(() => {
        if (!cancelled) setBusy(false);
      });
    return () => {
      cancelled = true;
    };
  }, [loadMoments]);

  function ask(prompt: string, work: () => Promise<void>) {
    if (!writes) return;
    setConfirm({
      prompt,
      run: async () => {
        setConfirm(null);
        await run(work);
      },
    });
  }

  const detail = moments.find((item) => item.id === detailId) ?? null;
  const momentId = detail?.id;

  async function refreshDetail(id: string) {
    const body = await readJson<unknown>(client, accountPath(account, `moments/${encodeURIComponent(id)}`));
    const next = readMoments({ items: [body] })[0];
    if (!next) return;
    setMoments((items) => items.map((item) => (item.id === id ? next : item)));
  }

  async function probeCall(body: Record<string, unknown>) {
    const report = await readJson<unknown>(client, accountPath(account, "dev/channels-live-probe"), {
      method: "POST",
      body: JSON.stringify(body),
    });
    const view = readProbe(report);
    setProbe(view);
    const rows = readSquare(report);
    if (rows.length) setSquare(rows);
  }

  return (
    <main className="workspace lab-page">
      <p className="lab-banner">{t("lab.banner")}</p>
      <label className="lab-row">
        <input type="checkbox" checked={writes} onChange={(event) => setWrites(event.target.checked)} />
        {t("lab.allowWrites")}
      </label>
      <p className="lab-note">{t("lab.writeHint")}</p>
      {note && <p className="lab-note">{note}</p>}
      {confirm && (
        <div className="lab-card lab-confirm" role="dialog" aria-label={confirm.prompt}>
          <p>{confirm.prompt}</p>
          <div className="lab-actions">
            <button type="button" disabled={busy} onClick={() => void confirm.run()}>
              {t("lab.confirm")}
            </button>
            <button type="button" className="secondary" onClick={() => setConfirm(null)}>
              {t("lab.cancel")}
            </button>
          </div>
        </div>
      )}

      <section aria-label={t("lab.moments")}>
        <h2>{t("lab.moments")}</h2>
        <div className="lab-actions">
          <button type="button" disabled={busy} onClick={() => void run(loadMoments)}>
            {busy ? t("lab.loading") : t("lab.refresh")}
          </button>
          <input value={postText} onChange={(event) => setPostText(event.target.value)} placeholder={t("lab.postPlaceholder")} maxLength={2000} />
          <input
            type="file"
            accept="image/jpeg,image/png,image/webp"
            multiple
            aria-label={t("lab.addImages")}
            disabled={busy || postImages.length >= 9}
            onChange={(event) => {
              const files = event.target.files;
              event.target.value = "";
              if (!files?.length) return;
              void run(async () => {
                const { images, rejected } = await readDraftImages(files, postImages.length);
                setPostImages((current) => [...current, ...images].slice(0, 9));
                if (rejected) setNote(t("lab.imageRejected", { count: rejected }));
              });
            }}
          />
          <button
            type="button"
            disabled={!writes || busy || (!postText.trim() && postImages.length === 0)}
            onClick={() =>
              ask(t("lab.confirmPublish", { count: postImages.length }), async () => {
                const text = postText.trim();
                const images = postImages.map((image) => ({ contentType: image.contentType, dataBase64: image.dataBase64 }));
                await readJson(client, accountPath(account, "moments"), {
                  method: "POST",
                  headers: { "Idempotency-Key": crypto.randomUUID() },
                  body: JSON.stringify({ text, images, visibility: { mode: "private", usernames: [] } }),
                });
                setPostText("");
                setPostImages([]);
                await loadMoments();
              })
            }
          >
            {t("lab.publish")}
          </button>
        </div>
        {postImages.length > 0 && (
          <ol className="lab-list">
            {postImages.map((image, index) => (
              <li key={image.key} className="lab-actions">
                <span>{t("lab.imageItem", { index: index + 1, type: image.contentType, bytes: image.byteLength })}</span>
                <button type="button" disabled={index === 0} onClick={() => setPostImages((current) => moveDraftImage(current, index, -1))}>
                  {t("lab.moveUp")}
                </button>
                <button type="button" disabled={index === postImages.length - 1} onClick={() => setPostImages((current) => moveDraftImage(current, index, 1))}>
                  {t("lab.moveDown")}
                </button>
                <button type="button" onClick={() => setPostImages((current) => current.filter((item) => item.key !== image.key))}>
                  {t("lab.removeImage")}
                </button>
              </li>
            ))}
          </ol>
        )}
        {moments.length === 0 ? (
          <p className="lab-note">{t("lab.empty")}</p>
        ) : (
          <ul className="lab-list">
            {moments.map((item, index) => (
              <li key={item.id} className="lab-card">
                <div className="lab-actions">
                  <strong>{index + 1}</strong>
                  <span>{item.createdAt ? new Date(item.createdAt * 1000).toISOString().slice(0, 16).replace("T", " ") : ""}</span>
                  <button type="button" onClick={() => setDetailId(item.id)}>
                    {t("lab.detail")}
                  </button>
                  <button type="button" disabled={!writes || busy} onClick={() => ask(t("lab.confirmLike"), () => likeMoment(item.id))}>
                    {t("lab.like")}
                  </button>
                </div>
                <p>{item.text.hidden ? t("lab.hidden") : item.text.text}</p>
                <p className="lab-note">
                  {t("lab.likes", { count: item.likeCount })} · {t("lab.comments", { count: item.commentCount })} ·{" "}
                  {t("lab.images", { count: item.imageCount })}
                </p>
              </li>
            ))}
          </ul>
        )}
        {detail && (
          <div className="lab-card">
            <h2>{t("lab.detail")}</h2>
            <p>{detail.text.hidden ? t("lab.hidden") : detail.text.text}</p>
            <ul className="lab-list">
              {detail.comments.map((comment) => (
                <li key={`${comment.hidden}:${comment.text}`}>{comment.hidden ? t("lab.hidden") : comment.text}</li>
              ))}
            </ul>
            <div className="lab-actions">
              <input value={commentText} onChange={(event) => setCommentText(event.target.value)} placeholder={t("lab.commentPlaceholder")} maxLength={500} />
              <button
                type="button"
                disabled={!writes || busy || !commentText.trim() || !momentId}
                onClick={() => momentId && ask(t("lab.confirmComment"), () => commentMoment(momentId))}
              >
                {t("lab.comment")}
              </button>
            </div>
          </div>
        )}
      </section>

      <section aria-label={t("lab.live")}>
        <h2>{t("lab.live")}</h2>
        <p className="lab-note">{t("lab.probeHint")}</p>
        <p className="lab-note">{t("lab.noGifts")}</p>
        <div className="lab-actions">
          <button type="button" disabled={busy} onClick={() => void run(() => probeCall({ kind: "live-square" }))}>
            {t("lab.loadSquare")}
          </button>
        </div>
        {square.length === 0 ? (
          <p className="lab-note">{t("lab.empty")}</p>
        ) : (
          <ul className="lab-list">
            {square.map((row) => (
              <li key={row.index} className="lab-card">
                <div className="lab-row">
                  <span>
                    {t("lab.liveStatus")} {row.liveStatus ?? "—"}
                  </span>
                  <span>
                    {t("lab.online")} {row.onlineCount ?? "—"}
                  </span>
                  <span>
                    {t("lab.stream")} {row.hasStreamUrl === null ? t("lab.streamUnknown") : row.hasStreamUrl ? t("lab.streamYes") : t("lab.streamNo")}
                  </span>
                  <button type="button" onClick={() => setPicked(row.index)}>
                    {picked === row.index ? t("lab.selected") : t("lab.selectRow")}
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
        <div className="lab-actions">
          <button
            type="button"
            disabled={busy || picked === null}
            onClick={() => picked !== null && void run(() => probeCall({ kind: "live-object", fromSquare: picked }))}
          >
            {t("lab.object")}
          </button>
          <button
            type="button"
            disabled={!writes || busy || picked === null}
            onClick={() => picked !== null && ask(t("lab.confirmJoin"), () => probeCall({ kind: "live-join", fromSquare: picked, allowJoin: true }))}
          >
            {t("lab.join")}
          </button>
          <button
            type="button"
            disabled={busy || picked === null}
            onClick={() => picked !== null && void run(() => probeCall({ kind: "live-msg", fromSquare: picked }))}
          >
            {t("lab.danmaku")}
          </button>
          <label>
            {t("lab.likeCount")}
            <input
              type="number"
              min={1}
              max={5}
              value={likeCount}
              onChange={(event) => setLikeCount(Math.min(5, Math.max(1, Number(event.target.value) || 1)))}
            />
          </label>
          <button
            type="button"
            disabled={!writes || busy || picked === null}
            onClick={() =>
              picked !== null && ask(t("lab.confirmLiveLike"), () => probeCall({ kind: "live-like", fromSquare: picked, allowWrite: true, count: likeCount }))
            }
          >
            {t("lab.liveLike")}
          </button>
          <button type="button" disabled title={t("lab.liveCommentReason")}>
            {t("lab.comment")}
          </button>
        </div>
        <p className="lab-note">{t("lab.liveCommentReason")}</p>
        {probe && (
          <div className="lab-probe">
            <p>
              {probe.kind} · {t("lab.status", { code: String(probe.baseRet ?? "—") })} · {probe.transferStatus ?? "—"} · {probe.jsonRet ?? "—"}
            </p>
            <p>
              {t("lab.hasLiveCookies")}: {probe.hasLiveCookies ? t("lab.yes") : t("lab.no")}
            </p>
            <p>{t("lab.keys")}</p>
            <ul className="lab-list">
              {probe.keys.map((key) => (
                <li key={`${key.path}:${key.type}`}>
                  {key.path} · {key.type}
                </li>
              ))}
            </ul>
          </div>
        )}
      </section>
    </main>
  );

  async function likeMoment(id: string) {
    await readJson(client, accountPath(account, `moments/${encodeURIComponent(id)}/likes`), {
      method: "POST",
      headers: { "Idempotency-Key": crypto.randomUUID() },
      body: "{}",
    });
    await refreshDetail(id);
    await loadMoments();
  }

  async function commentMoment(id: string) {
    const text = commentText.trim();
    await readJson(client, accountPath(account, `moments/${encodeURIComponent(id)}/comments`), {
      method: "POST",
      headers: { "Idempotency-Key": crypto.randomUUID() },
      body: JSON.stringify({ text }),
    });
    setCommentText("");
    await refreshDetail(id);
    await loadMoments();
  }
}
