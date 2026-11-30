---
id: known-limits-link-issues
name: Known limits link an issue
mode: warning
report: coderabbit
---

Read the pull request description. Find every known limit it states: a
sentence or list item under a heading or label such as "Known limit",
"Known limits" or "Not fixed".

Pass if there is no known limit, or if every known limit links a GitHub issue
(`#1234` or an issue URL).
Fail if any known limit links no issue. Quote each such limit.
