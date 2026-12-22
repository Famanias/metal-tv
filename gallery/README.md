# Metal TV gallery

An optional web page for your group's clips. One person runs it on a home server or a cheap VPS, everyone uploads from Metal TV, and each clip gets a link that plays in any browser.

Metal TV works without it. There are no accounts, no database and no tracking.

- **Clip links** (`/c/...`) open for anyone who has the link. Links are random and can't be guessed.
- **The clip list** (`/`) is private. It needs the viewer password or the upload token.
- **Uploading and deleting** need the upload token.

## Set up in 5 minutes

You need a server, a domain name pointing at it, [Rust](https://rustup.rs) and [Caddy](https://caddyserver.com), which handles HTTPS.

1. Build it:

   ```sh
   cargo build --release
   ```

2. Run it once without settings. It stops and prints a new random token:

   ```sh
   ./target/release/metal-gallery
   ```

3. Start it with your settings:

   ```sh
   export METAL_GALLERY_TOKEN='the token from step 2'
   export METAL_GALLERY_VIEW_PASSWORD='a long phrase for your friends'
   export METAL_GALLERY_PUBLIC_URL='https://clips.example.com'
   ./target/release/metal-gallery
   ```

4. Put this in your `Caddyfile` and reload Caddy:

   ```
   clips.example.com {
       reverse_proxy 127.0.0.1:8480
   }
   ```

Open `https://clips.example.com` and sign in.

### With Docker

```sh
docker build -t metal-gallery .
docker run -d --init --restart unless-stopped --name metal-gallery \
  -p 127.0.0.1:8480:8480 -v metal-clips:/data \
  -e METAL_GALLERY_TOKEN='...' \
  -e METAL_GALLERY_VIEW_PASSWORD='...' \
  -e METAL_GALLERY_PUBLIC_URL='https://clips.example.com' \
  metal-gallery
```

## Connect Metal TV

In Metal TV's sharing settings, choose **HTTP endpoint** and enter:

- Address: `https://clips.example.com/upload`
- Token: your upload token

To test without the app:

```sh
curl -H "Authorization: Bearer $METAL_GALLERY_TOKEN" -H "Content-Type: video/mp4" \
  -H "X-Filename: test.mp4" --data-binary @test.mp4 https://clips.example.com/upload
```

To delete a clip, sign in with the upload token and open it, or:

```sh
curl -X DELETE -H "Authorization: Bearer $METAL_GALLERY_TOKEN" https://clips.example.com/c/<id>
```

## Settings

| Variable | Default | |
|---|---|---|
| `METAL_GALLERY_TOKEN` | none, required | Upload token, 16 or more characters |
| `METAL_GALLERY_VIEW_PASSWORD` | none | Opens the clip list, 10 or more characters |
| `METAL_GALLERY_PUBLIC_INDEX` | `0` | `1` shows the clip list to everyone |
| `METAL_GALLERY_PUBLIC_URL` | `http://127.0.0.1:8480` | The address people open; used in links |
| `METAL_GALLERY_LISTEN` | `127.0.0.1:8480` | Where the server listens |
| `METAL_GALLERY_DATA` | `./data` | Folder for the clips |
| `METAL_GALLERY_MAX_FILE_MB` | `512` | Largest clip |
| `METAL_GALLERY_MAX_TOTAL_MB` | `20480` | Space for all clips; uploads stop when it's full |

Everyone who uploads shares one token. If it leaks, change it and restart. A restart also signs everyone out.

## Backup

Copy the data folder. Each clip is `<id>.mp4` plus a small `<id>.json` with its name and date. To restore, stop the gallery, put the files back and start it.

## Limits

- Without HTTPS, passwords and clips travel in the open. Keep it on localhost or behind a proxy like Caddy.
- Failed sign-ins aren't limited, so use a long viewer password.
- Clips are served as uploaded. Browsers play H.264 everywhere; HEVC and AV1 depend on the device. Browsers play only the first audio track.
- Nothing is deleted automatically. When space runs out, uploads are refused until you delete clips.
- Up to 4 uploads run at once. Others are asked to try again.
- Discord fetches the video to show its preview, so the address must be reachable from the internet. Very large clips may only show as a link.
- Run one gallery per data folder.
