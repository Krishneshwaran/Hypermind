# Sub-processors

*Draft of 2026-12-15. Keep this list current and tell business customers before adding one [LAWYER: notice period].*

| Company | What for | What data | Region | Always on? |
|---------|----------|-----------|--------|------------|
| Neon (Databricks) | Database | all text, accounts, billing state | [OPEN: region, AWS us-east-2 today] | yes |
| Qdrant Cloud | Vector search | vectors and the text of passages (needed for keyword search), team and item ids | [OPEN: eu-central today] | yes |
| Cloudflare (R2, DNS, CDN) | File storage, DNS, protection | frames, covers, uploaded files, raw extraction JSON; request metadata | [OPEN] | yes |
| [OPEN: hosting provider for API, worker, web] | Running the service | everything above, in transit and in memory | [OPEN] | yes |
| Stripe | Payments | name, email, card details (Stripe only), plan | Stripe's regions | if you pay |
| Resend (or the chosen email provider) | Email | your email address and the message | [OPEN] | yes |
| OpenAI / Anthropic / Google | Answers, summaries, picture and video understanding | the passages, frames or video needed for that request | provider's regions | **only if your team owner switches it on** |
| ElevenLabs | Speech to text | the audio of items you save | provider's regions | **only if your team owner switches it on** |
| Sentry or similar [NOT BUILT] | Error reports | stack traces without content | [OPEN] | if added |

Self-hosted alternatives exist for the AI and speech steps (local models), which keep that data inside the service.
