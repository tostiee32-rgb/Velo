# Velo Flow Cloud Relay

End-to-end encrypted Cloudflare Workers + SQLite Durable Objects relay for Velo Flow.

- **Zero-code iOS Home Screen pairing**: Scan the QR code in iOS Safari and tap **Share → Add to Home Screen**. The AES-256-GCM key stays in the `#` URL fragment so the Home Screen app opens already paired.
- **Fast WebSocket-first sync**: Pushes initial snapshot and incremental updates over a single WebSocket connection with parallel decryption and lazy image loading.
- **Zero-knowledge privacy**: All messages, links, photos, and files are encrypted with **AES-256-GCM** on your PC and phone before touching Cloudflare.

## Deploy (Free Tier)

```bash
cd flow-relay
npm install
npx wrangler login
npx wrangler deploy
```

Paste your deployed Worker HTTPS URL into **Velo → `velo://flow`**, click **Connect**, and scan the QR code in iOS Safari (**Share → Add to Home Screen**).
