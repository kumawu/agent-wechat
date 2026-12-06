---
"@agent-wechat/cli": patch
"@agent-wechat/rust-crates": patch
---

A hidden development probe can read the first page of the Moments timeline and report only the service code, the number of posts, whether a post id was present, and how long it took. It is off unless `wx serve --moments-probe` or `AGENT_WECHAT_MOMENTS_PROBE=1` is set, and the call needs the `admin` scope. It does not publish, like, comment, or upload.
