---
"@agent-wechat/cli": major
"@agent-wechat/shared": patch
"@agent-wechat/rust-crates": patch
---

A signed-in native account can list its Moments timeline, one person's posts, and one post, and can publish a text post or up to nine images in order, like, comment, and delete its own post. A new post is private unless another visibility is set. Callers that omitted visibility and expected friends need to send `friends` explicitly. `private` is only the author. A preview reports image count and size without uploading. `share-with` and `exclude` are refused before sending. Image results include the remote address when the service sent one; the byte length and hash stay empty because the bytes are not downloaded. A failed Moments call names the CGI and whether the service, the decoder or the transport stopped it, and includes the service code, envelope code, HTTP status and a short server message when those exist. `wx dev moments-shape` can print field numbers and lengths when the probe switch is on. `wx dev moments-sync-probe` reads Moments sync once under that same switch and returns field lengths, plus the value of a top-level varint. Writes are limited to eight per account per minute.
