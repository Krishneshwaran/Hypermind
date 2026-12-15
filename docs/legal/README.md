# Legal and compliance drafts

**These are drafts written by an engineer from what the code actually does. They are not legal advice and must be
reviewed and adapted by a lawyer qualified in the countries where HyperMind will be sold (at least the seller's country,
the EU/UK, and the US states where customers are) before launch.** Every `[LAWYER]` marks a point that needs a
decision or wording from them; every `[OPEN]` is a business decision (see docs/15-open-decisions.md, D55).

| File | What it is |
|------|------------|
| [privacy-policy.md](privacy-policy.md) | What is collected, why, who else sees it, how long it is kept, people's rights |
| [terms-of-service.md](terms-of-service.md) | The agreement with customers, acceptable use, fees, liability |
| [subprocessors.md](subprocessors.md) | Every outside company that touches customer data, and what for |
| [dpa-outline.md](dpa-outline.md) | Outline of the Data Processing Agreement business customers ask for |
| [data-retention.md](data-retention.md) | How long each kind of data is kept, and the job that enforces it |
| [security.md](security.md) | Security measures in plain words, and how to report a problem |

Facts these documents rely on, and where they come from in the code:
- No cookies and no trackers: the web app keeps the sign-in token in the browser's session storage (`apps/web/src/api/client.ts`).
- Passwords are argon2id hashes; sessions, reset and invitation tokens are stored only as SHA-256 (`authflows.rs`, `tokens.rs`).
- Deleting an account erases its private spaces, vectors and files at once (`DELETE /v1/me`, `authflows.rs`).
- Housekeeping removes spent tokens, old sessions and old email bodies (`services/worker/.../maintenance.py`).
- Content leaves the system only to the AI and speech providers a team owner switches on (`services/worker/.../llm.py`, `transcript.py`).
