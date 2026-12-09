---
"@agent-wechat/cli": patch
"@agent-wechat/rust-crates": patch
---

Add a gated Channels live probe. It reports route names, status codes, JSON key types, and live-card element names. Live ids, cookies, and stream addresses stay in memory and are omitted from the result. Live like sends when its write gates pass. Live comment stays refused. A failed call reports its stage and code, not the response body.
