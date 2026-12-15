# Data Processing Agreement: outline

*Business customers (teams that save their company's information) will ask for a DPA. This is the structure to give a lawyer; the
technical annexes can be filled from the code and docs/12-security.md.* [LAWYER: full text, SCCs/UK addendum where needed]

1. **Roles.** The customer is controller of the content its members save; HyperMind is processor. For account and billing data of the
   customer's members, HyperMind is controller.
2. **Subject matter and duration.** Providing the service while the agreement lasts; data is deleted or returned afterwards.
3. **Instructions.** Process only to provide the service as configured by the customer's owners; tell the customer if an instruction
   seems unlawful.
4. **Confidentiality.** Staff access to content only where needed for support, with the customer's consent, logged.
5. **Security (Annex II).** Per [security.md](security.md): isolation by team in every query with an automated test suite, hashed
   passwords, sealed two-factor secrets, TLS, audit log, backups and a tested restore, key rotation, limited access.
6. **Sub-processors (Annex III).** [subprocessors.md](subprocessors.md); notice of changes; the right to object.
7. **Transfers.** [LAWYER]
8. **Assistance.** Export (`GET /v1/export`), deletion (`DELETE /v1/me`, `POST /v1/forget`), access requests, impact assessments.
9. **Breach.** Notify without undue delay and within 48 hours of becoming aware [OPEN].
10. **Audit.** Annual security summary; audits on reasonable notice [OPEN].
11. **Return and deletion.** Export on request; deletion within 30 days of the end, backups within 14 more.
