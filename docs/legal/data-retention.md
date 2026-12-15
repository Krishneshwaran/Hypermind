# Data retention

*Draft of 2026-12-15. The "removed by" column is what the code does today; periods marked [OPEN] are decisions.*

| Data | Kept | Removed by |
|------|------|-----------|
| Saved items, passages, frames, vectors, files | until you delete them or your account | you (item, period, account); `DELETE /v1/me`; `POST /v1/forget` |
| Account (email, name, password hash, two-factor) | until you delete the account | `DELETE /v1/me` |
| Devices / sessions | active until you sign out or 30 days; revoked or expired ones are removed after 30 more days | maintenance job |
| Verification, reset and invitation tokens | spent or expired ones removed after 7 days (invitations 30) | maintenance job |
| Emails we sent | body removed after 30 days, the record after 365 days | maintenance job |
| Audit log (sign-ins, security and admin actions) | 2 years | maintenance job |
| Usage ledger (what was metered) | 400 days | maintenance job |
| Payment webhook payloads | emptied after 180 days; Stripe keeps the invoices | maintenance job |
| Backups | 14 days (database dumps), then deleted | backup script [OPEN: provider retention] |
| Support correspondence | [OPEN] | manual |

Deleting an account removes its private spaces from the database, the vector store and file storage immediately; the same data
disappears from backups when those expire. Items you saved into a shared team stay with the team.
The job is `services/worker/src/hypermind_worker/maintenance.py` (hourly); its steps are unit-tested to touch only expired
records and never saved content.
