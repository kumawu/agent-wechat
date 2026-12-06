---
"@agent-wechat/cli": patch
"@agent-wechat/shared": patch
"@agent-wechat/rust-crates": patch
---

A signed-in native account can list its Moments timeline, one person's posts, and one post, and can publish a text or image post, like, comment, and delete its own post. `private` is only the author. `share-with` and `exclude` are refused before sending. Image results include the remote address when the service sent one. A non-zero service code is returned as `moments_rejected` with `serviceCode`. Writes are limited to eight per account per minute.
