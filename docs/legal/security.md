# Security

*Written 2026-12-15 from the code. Reporting address: [OPEN: security@ address]. Machine-readable contact:
`/.well-known/security.txt` on the web app.*

## What we do

- **Every team's data is separate.** Every database query and every vector query is filtered by team. An automated suite
  (`tools/e2e/tenant_isolation.py`) tries to read one team's data from another team on every endpoint and runs before releases.
- **Passwords** are stored as argon2id hashes. Sign-in tokens, reset links and invitation links are stored only as hashes and work once
  (sign-in tokens for 30 days, reset links for 1 hour, invitations for 7 days).
- **Two-factor sign-in** (authenticator app) with recovery codes. Secrets are encrypted at rest; a code works only once.
- **Sign-in protection:** limits per account and per network, a sign-up limit, and the same answer for known and unknown emails on reset.
- **Your devices:** list and sign out any device; changing the password signs out the others; a reset signs out all.
- **In transit:** TLS everywhere; security headers on every response; no third-party scripts in the web app.
- **Saved content is not trusted.** Text saved from the web may contain instructions meant for AI tools; we label it as reference material.
- **Secrets** live in the host's secret store, never in the code, and are rotated on a schedule.
- **Backups** are taken daily and restored in a drill before launch and monthly.
- **An audit log** records sign-ins, security changes, invitations, plan changes and every operator action.

## What we do not do (yet)

End-to-end encryption (search and AI need to read the text on the server) [OPEN D54: a local-only vault]; SOC 2 or ISO 27001 [OPEN];
single sign-on [planned for Business]; a bug bounty [OPEN].

## Reporting a problem

Email [OPEN: address] with what you found and how to reproduce it. Do not access other people's data or disrupt the service while
testing. We reply within 3 working days, fix serious issues first, and thank you in public if you want.
