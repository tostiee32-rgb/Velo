# Velo Flow Cloud Relay (Opera GX Mode)

Host your own **permanent, free, end-to-end encrypted** Velo Flow relay on Cloudflare Workers Free Plan (100,000 requests/day + 5 GB SQLite storage + global edge CDN + WebSockets).

- **Instant `<50ms` iOS open** — one permanent HTTPS URL that never changes and never says `"no tunnel"`.
- **Works anywhere** — through any VPN, Wi-Fi, 4G/5G, and even when your PC is asleep or off.
- **Zero-knowledge privacy** — all messages, links, and photos are encrypted with **AES-256-GCM** on your PC and iPhone before touching Cloudflare. The encryption key stays in the `#` URL fragment and local device storage.

## Deploy in 30 Seconds (Free Forever)

```bash
cd flow-relay
npm install
npx wrangler login
npx wrangler deploy
```

Copy the deployed `https://velo-flow-relay.<your-subdomain>.workers.dev` URL into **Velo → `velo://flow` → Cloud Sync (Opera GX Mode)**, click **Connect**, and scan the QR code once on iOS Safari (**Share → Add to Home Screen**).
