---
"@agent-wechat/cli": minor
"@agent-wechat/shared": minor
"@agent-wechat/rust-crates": minor
---

Moments posts can be listed, read, published, liked and commented on through the HTTP API and `wx moments`. Reads use the `read` scope. Writes use the `send` scope and require an idempotency key. A post is text, up to nine JPEG, PNG or WebP images, or both, with visibility `friends`, `private`, `shareWith` or `exclude`. The SNS request layout is not in this repository: a native account returns `moments_protocol_unavailable` and nothing is sent. The local simulator keeps posts in memory for that process. `wechat-protocol` adds `moments::unavailable` for that refusal.
