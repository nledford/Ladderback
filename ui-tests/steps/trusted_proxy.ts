// Steps of the journey behind a trusted reverse proxy (§10.1, decision 214):
// a daemon of the scenario's own with proxy sign-in on, and a proxy on
// loopback that forwards the browser's requests to its proxy socket, as Caddy
// or nginx would after their auth server signed the admin in.

import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises";
import { type IncomingHttpHeaders, request as forward } from "node:http";
import { createServer, type Server } from "node:https";
import { connect } from "node:net";
import path from "node:path";
import { promisify } from "node:util";

import { After, Given } from "@cucumber/cucumber";

import { type BrowserWorld, startServer } from "../support/world.ts";
import { folders, setPassword } from "./sign_in.ts";

// One per scenario: the world is new for each.
const proxies = new WeakMap<BrowserWorld, Server>();

/** A self-signed certificate and its key, made in `scratch` with `openssl`,
 *  for the proxy's HTTPS. A proxy session's cookie is `Secure`, as a real
 *  proxy serves HTTPS, and WebKit keeps no `Secure` cookie from a page
 *  served over plain HTTP, even on loopback. */
async function selfSigned(scratch: string): Promise<{ cert: Buffer; key: Buffer }> {
  const [certPath, keyPath] = [path.join(scratch, "proxy.crt"), path.join(scratch, "proxy.key")];
  await promisify(execFile)("openssl", [
    "req",
    "-x509",
    "-newkey",
    "rsa:2048",
    "-nodes",
    "-days",
    "1",
    "-subj",
    "/CN=127.0.0.1",
    "-keyout",
    keyPath,
    "-out",
    certPath,
  ]);
  return { cert: await readFile(certPath), key: await readFile(keyPath) };
}

/** `headers` with the browser's own `Remote-User` replaced by `admin`, as a
 *  proxy sets it from its auth server's answer. */
function vouched(headers: IncomingHttpHeaders, admin: string): IncomingHttpHeaders {
  const out = { ...headers };
  delete out["remote-user"];
  out["remote-user"] = admin;
  return out;
}

/** A proxy on loopback, over HTTPS with `tls`, that sends every request, the
 *  events stream's upgrade included, to the socket at `socketPath`, vouching
 *  for `admin`. It forwards the browser's `Host` unchanged. */
async function proxyTo(
  socketPath: string,
  admin: string,
  tls: { cert: Buffer; key: Buffer },
): Promise<{ server: Server; url: string }> {
  const server = createServer(tls, (incoming, outgoing) => {
    const upstream = forward(
      { socketPath, method: incoming.method, path: incoming.url, headers: vouched(incoming.headers, admin) },
      (answer) => {
        outgoing.writeHead(answer.statusCode ?? 502, answer.rawHeaders);
        answer.pipe(outgoing);
      },
    );
    upstream.on("error", () => outgoing.destroy());
    incoming.pipe(upstream);
  });
  server.on("upgrade", (incoming, browser, head: Buffer) => {
    const upstream = connect(socketPath, () => {
      const lines = [`${incoming.method} ${incoming.url} HTTP/1.1`];
      for (const [name, value] of Object.entries(vouched(incoming.headers, admin))) {
        for (const one of [value ?? []].flat()) lines.push(`${name}: ${one}`);
      }
      upstream.write(`${lines.join("\r\n")}\r\n\r\n`);
      upstream.write(head);
      browser.pipe(upstream);
      upstream.pipe(browser);
    });
    upstream.on("error", () => browser.destroy());
    browser.on("error", () => upstream.destroy());
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  assert.ok(address !== null && typeof address === "object");
  return { server, url: `https://127.0.0.1:${address.port}` };
}

After(async function (this: BrowserWorld) {
  const server = proxies.get(this);
  if (!server) return;
  server.closeAllConnections();
  server.close();
  await once(server, "close");
});

// The proxy runs as the scenario's own user, the account `trusted-proxies`
// names. The scratch folder is in `/tmp`, so the socket's path fits the
// system's limit; the After hook of live.ts stops the daemon and removes it.
Given(
  "a daemon with sign-in on behind a trusted reverse proxy that vouches for {string}",
  async function (this: BrowserWorld, admin: string) {
    const uid = process.getuid?.();
    assert.ok(uid !== undefined, "proxy sign-in needs a Unix system");
    const scratch = await mkdtemp("/tmp/lb-ui-proxy-");
    await setPassword(scratch, "demo-admin-pass");
    const dirs = folders(scratch);
    const socket = path.join(scratch, "proxy.sock");
    const config = [
      "schema = 1",
      "",
      "[serve.proxy-auth]",
      `trusted-proxies = ["unix:${uid}"]`,
      `admin-user = ${JSON.stringify(admin)}`,
      `socket = ${JSON.stringify(socket)}`,
      "",
    ].join("\n");
    const configDir = dirs.LADDERBACK_CONFIG_DIR;
    assert.ok(configDir);
    await mkdir(configDir, { recursive: true });
    await writeFile(path.join(configDir, "config.toml"), config);
    const { child } = await startServer(scratch, dirs);
    this.ownServer = { child, scratch };
    const { server, url } = await proxyTo(socket, admin, await selfSigned(scratch));
    proxies.set(this, server);
    this.baseUrl = url;
    // The certificate is the scenario's own, which no browser trusts.
    this.contextOptions = { ...this.contextOptions, ignoreHTTPSErrors: true };
  },
);
