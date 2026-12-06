---
"@agent-wechat/cli": patch
"@agent-wechat/shared": patch
"@agent-wechat/rust-crates": patch
---

A signed-in native account can list its Moments timeline, one person's posts, and one post. Image results include the remote address when the service sent one. A non-zero service code is returned as `moments_rejected` with `serviceCode`. Publishing, likes and comments still refuse before sending.
