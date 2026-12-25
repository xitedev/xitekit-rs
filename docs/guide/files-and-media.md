# Files and media

Serving media, signed media URLs, the media library redirect, file values and uploads. The spatie media bridge: [`../spatie-packages.md`](../spatie-packages.md).

- Media (D130): serve stored files from one endpoint outside `/_xk/` (`GET` and `HEAD`) that
  checks the session, the record's scope and the ability on every request and answers
  `media_answer(bytes, &stored_mime, &stored_name)`: `Content-Type` as detected at upload,
  `nosniff`, `no-store`, `CSP: sandbox; default-src 'none'`, `CORP: same-origin`, and
  `Content-Disposition: attachment` (`content_disposition`) for anything but a raster image.
  `media_answer` checks nothing itself. An unknown id, a record outside the scope, a missing
  ability, and every failure after that decision (a non-canonical id, a file missing on the
  disk, a storage error) all answer `Ok(media_not_found())`, a bare `404` (an `Err` or `?`
  would become the HTML error page or a `500`). Keep the route out of every CORS layer (the
  framework's covers `api/*` by default), out of `SecurityHeaders::static_paths` and away
  from ETag layers. The URLs of `spatie::media::MediaField::existing` come from the disk, not
  this endpoint: object-store presigned URLs bind no login session and do not meet D134.

- Signed media URLs (D134), the one grant allowed in a URL: `SignedMedia::minutes(n)` (clamped
  to 1 to 15) issues `signer.url(&request, actor_key, "/media/1")` (`?expires=…&signature=…`,
  HMAC-SHA-256 over the host with its port, the raw path and `expires` under a key derived
  from `APP_KEY`, the actor key and the login session's secret). The secret is renewed by
  `signed_in` and `revoke_locked_states`: call one on every sign-in and actor change, or old
  URLs keep verifying in that session (and a session without a secret mints one lazily, last
  write wins). Give the path exactly as the browser sends it, and serve issue and media
  requests on the same host and port. Issue URLs only in answers to actors who may see the
  media and send those answers through `SignedMedia::answer(..)` (exactly `no-store`). The
  media route calls `signer.verify(&request, actor_key)` first (exactly `expires` then
  `signature`, live, same actor and session, constant-time compare), then re-checks scope and
  ability as for D130, and
  answers `signed_media_answer(..)` (the D130 headers plus `Referrer-Policy: no-referrer`) or
  `Ok(media_not_found())` for every refusal. Never log the query of a media request (access
  logs, traces, error reports). An edge host (CDN) that cannot read the session is the
  application's to make conform (D134 item 5).

- Media library redirect (D143): payloads always carry the D134 URL. After `verified`
  (the signed URL checked) and the scope and ability re-check, the route streams the file
  through the media library (the default) or, for `GET`, answers
  `MediaRedirect::seconds(60).answer(&request, &verified, mime, name, issue)`: a `302` with no
  body, `no-store` and `no-referrer` to the temporary URL `issue` gets from the storage's
  presigned `GET` of that file, signing the `TemporaryOverrides` (type, `no-store`, and
  `attachment` for everything but raster images). The lifetime is the shorter of 60 seconds
  and what the signed URL has left (a second less); the URL must be `https`, on another host,
  without the grant. Keep the storage on another registrable domain with private objects, no
  app cookies, no CORS reads and no cache unless keyed on the full URL after verifying the signature;
  list it in the CSP's `img-src` and `media-src` only; never log the `Location`. Refusals,
  and every failure of `answer`, stay `media_not_found()`. `HEAD` and the signed URL's last
  second still stream, so keep the stream path working.

- A `file` or `media_gallery` field gets no initial value from `Form::field` (D69 item 7): the
  client then keeps its `existing` media. Set `.value(..)` only to list the media to keep.

- Uploads (D69, D128): `Uploads` receives, resolves and consumes them. `receive(&request,
  &form, name, may_save)` answers `404` for an unknown or hidden field before the `403` for
  no save ability or a readonly field, then checks the type detected from the content, and
  answers `201` with `no-store`; every unusable token on a save is the same `422` under the
  field (`UPLOAD_REFUSED_MESSAGE`, the `en` text of `form.validation.upload_invalid`); moving a consumed file into
  the application's media storage and detaching the media a save leaves out stay the
  application's, unless it uses spatie-laravel-medialibrary with the `spatie-media` feature
  (`spatie::media::MediaField`, see [`docs/spatie-packages.md`](../spatie-packages.md), also
  for a disk per tenant).
