import assert from "node:assert/strict";
import { createServer } from "node:http";
import { request as httpRequest } from "node:http";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const rendererModule = process.env.SCRIPTOR_PAGE_RENDERER_MODULE ?? "./page-renderer.mjs";
const { createPinnedProxy, launchBrowser, launchOptions, privateIp, protectContext, render, sameNetwork } = await import(rendererModule);
const acquirerModule = process.env.SCRIPTOR_BINARY_ACQUIRER_MODULE ?? "./binary-acquirer.mjs";
const { acquire } = await import(acquirerModule);

assert.equal(privateIp("100.64.0.1"), true);
assert.equal(privateIp("198.18.0.1"), true);
assert.equal(privateIp("::7f00:1"), true);
for (const address of ["0.0.0.0", "192.0.0.8", "255.255.255.255", "::ffff:192.168.1.1", "64:ff9b::a00:1", "64:ff9b:1::1", "2002:c0a8:101::1", "fd00::1", "fe80::1%eth0", "fe90::1", "ff02::1", "not-an-address"]) {
  assert.equal(privateIp(address), true, `${address} must be refused`);
}
for (const address of ["93.184.216.34", "2606:2800:220:1::1", "::ffff:93.184.216.34", "64:ff9b::5db8:d822"]) {
  assert.equal(privateIp(address), false, `${address} must be accepted`);
}
const interfaces = { lo: [{ address: "::1", cidr: "::1/128", internal: true }, { address: "127.0.0.1", cidr: "127.0.0.1/8", internal: true }], wlan0: [{ address: "2a01:cb0c:1:2::10", cidr: "2a01:cb0c:1:2::10/128" }, { address: "192.168.1.20", cidr: "192.168.1.20/24" }] };
assert.equal(sameNetwork("2a01:cb0c:1:2::53", interfaces), true, "a neighbour with a public IPv6 address is local");
assert.equal(sameNetwork("2a01:cb0c:1:3::53", interfaces), false);
assert.equal(sameNetwork("93.184.216.34", interfaces), false);
assert.equal(sameNetwork("93.184.216.34"), false, "a public address is not on the network of this machine");
assert.equal(sameNetwork("192.168.1.53", interfaces), true);

const proxyServer = createServer((_request, response) => response.writeHead(502).end());
await new Promise((resolve) => proxyServer.listen(0, "127.0.0.1", resolve));
const address = proxyServer.address();
assert.ok(address && typeof address !== "string");
const proxy = `http://127.0.0.1:${address.port}`;
const redPixelsIn = async (browserName, screenshot) => {
  const browser = await launchBrowser(browserName, proxy);
  try {
    const page = await browser.newPage();
    return await page.evaluate(async (encoded) => {
      const image = new Image();
      image.src = `data:image/png;base64,${encoded}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      context.drawImage(image, 0, 0);
      return [...context.getImageData(0, 0, canvas.width, canvas.height).data]
        .filter((_value, index, values) => index % 4 === 0 && values[index] > 200 && values[index + 1] < 50 && values[index + 2] < 50)
        .length;
    }, screenshot.toString("base64"));
  } finally {
    await browser.close();
  }
};

const privateProxy = await createPinnedProxy(1024);
await new Promise((resolve) => {
  const request = httpRequest(privateProxy.address, { path: "http://127.0.0.1/private" });
  request.on("error", resolve);
  request.end();
});
assert.equal(privateProxy.failure()?.message, "web_private_target_refused", "the pinned proxy must refuse a private resource before a connection");
await new Promise((resolve) => privateProxy.server.close(resolve));

const redirectServer = createServer((_request, response) => {
  response.writeHead(302, { location: "http://127.0.0.1/private" }).end();
});
await new Promise((resolve) => redirectServer.listen(0, "127.0.0.1", resolve));
const redirectAddress = redirectServer.address();
assert.ok(redirectAddress && typeof redirectAddress !== "string");
const redirectProxy = await createPinnedProxy(1024, async (host) => {
  if (host === "public.test") return "127.0.0.1";
  throw new Error("web_private_target_refused");
});
const redirectBrowser = await launchBrowser("firefox", redirectProxy.address);
try {
  const page = await redirectBrowser.newPage();
  await page.goto(`http://public.test:${redirectAddress.port}/redirect`).catch(() => undefined);
  assert.equal(redirectProxy.failure()?.message, "web_private_target_refused", "a private redirect must be refused by the proxy before a connection");
} finally {
  await redirectBrowser.close();
  await new Promise((resolve) => redirectProxy.server.close(resolve));
  await new Promise((resolve) => redirectServer.close(resolve));
}

const binaryRedirectServer = createServer((_request, response) => {
  response.writeHead(302, { location: "http://private.test/private" }).end();
});
await new Promise((resolve) => binaryRedirectServer.listen(0, "127.0.0.1", resolve));
const binaryRedirectAddress = binaryRedirectServer.address();
assert.ok(binaryRedirectAddress && typeof binaryRedirectAddress !== "string");
const binaryOutput = await mkdtemp(join(tmpdir(), "scriptor-acquirer-private-"));
try {
  const publicOnly = async (value) => {
    if (new URL(value).hostname !== "public.test") throw new Error("web_private_target_refused");
  };
  await assert.rejects(
    acquire(["--url", `http://public.test:${binaryRedirectAddress.port}/redirect`, "--output-dir", binaryOutput, "--max-download-bytes", "1024"], {
      assertPublic: publicOnly,
      createPinnedProxy: (limit) => createPinnedProxy(limit, async (host) => {
        if (host === "public.test") return "127.0.0.1";
        throw new Error("web_private_target_refused");
      }),
    }),
    /web_private_target_refused/,
    "the binary acquirer must refuse a private redirect through the pinned proxy",
  );
} finally {
  await rm(binaryOutput, { recursive: true, force: true });
  await new Promise((resolve) => binaryRedirectServer.close(resolve));
}

// Sans ces en-têtes, Instagram répond par une page sans aucune donnée.
const seen = [];
const pageServer = createServer((request, response) => {
  seen.push(request.headers);
  response.writeHead(200, { "content-type": "text/html" }).end("<html></html>");
});
await new Promise((resolve) => pageServer.listen(0, "127.0.0.1", resolve));
const pageOutput = await mkdtemp(join(tmpdir(), "scriptor-acquirer-page-"));
try {
  for (const flags of [["--as-page"], []]) {
    await acquire(["--url", `http://public.test:${pageServer.address().port}/`, "--output-dir", pageOutput, "--max-download-bytes", "1024", ...flags], {
      assertPublic: async () => undefined,
      createPinnedProxy: (limit) => createPinnedProxy(limit, async () => "127.0.0.1"),
    });
  }
  assert.deepEqual(seen.map((headers) => headers["sec-fetch-mode"]), ["navigate", undefined]);
  assert.match(seen[0]["user-agent"], /^Mozilla/);
} finally {
  await rm(pageOutput, { recursive: true, force: true });
  await new Promise((resolve) => pageServer.close(resolve));
}

const rebindingOutput = await mkdtemp(join(tmpdir(), "scriptor-acquirer-rebinding-"));
let preflightChecks = 0;
try {
  await assert.rejects(
    acquire(["--url", "http://public.test/rebinding", "--output-dir", rebindingOutput, "--max-download-bytes", "1024"], {
      assertPublic: async (value) => {
        assert.equal(new URL(value).hostname, "public.test");
        preflightChecks += 1;
      },
      createPinnedProxy: (limit) => createPinnedProxy(limit, async (host) => {
        assert.equal(host, "public.test");
        assert.equal(preflightChecks, 1);
        throw new Error("web_private_target_refused");
      }),
    }),
    /web_private_target_refused/,
    "the binary acquirer must reject a host that rebinds to a private address after preflight",
  );
  assert.equal(preflightChecks, 1);
} finally {
  await rm(rebindingOutput, { recursive: true, force: true });
}

assert.throws(() => launchOptions("webkit", proxy), /web_renderer_unknown/);
assert.throws(() => launchOptions("lightpanda", proxy), /web_renderer_unknown/);

for (const browserName of ["firefox", "chromium"]) {
  const options = launchOptions(browserName, proxy);
  if (browserName === "chromium") {
    assert.ok(options.args.includes("--force-webrtc-ip-handling-policy=disable_non_proxied_udp"));
  } else {
    assert.equal(options.firefoxUserPrefs["media.peerconnection.enabled"], false);
  }

  const browser = await launchBrowser(browserName, proxy);
  try {
    const context = await browser.newContext({ permissions: [] });
    const protection = await protectContext(context);
    const page = await context.newPage();
    await page.setContent("<script>window.rtc = typeof RTCPeerConnection</script>");
    assert.equal(await page.evaluate(() => window.rtc), "undefined", `${browserName} must not expose WebRTC to page JavaScript`);
    assert.equal(protection.rejection(), undefined);

    await context.close();
  } finally {
    await browser.close();
  }
}

const fixtureServer = createServer((request, response) => {
  if (request.url === "/failure") {
    response.writeHead(503).end("temporarily unavailable");
    return;
  }
  if (request.url === "/app.js") {
    response.writeHead(200, { "content-type": "application/javascript" }).end("const canvas = document.querySelector('canvas'); canvas.getContext('2d').fillStyle = 'red'; canvas.getContext('2d').fillRect(0, 0, 100, 100); setTimeout(() => document.body.insertAdjacentHTML('beforeend', '<p>SPA loaded</p>'), 0); addEventListener('scroll', () => { if (innerHeight + scrollY >= document.documentElement.scrollHeight) { document.body.insertAdjacentHTML('beforeend', '<p>Lazy loaded</p>'); if (location.pathname === '/lazy-private') new Image().src = 'http://private.test/private'; } }, { once: true })");
    return;
  }
  if (request.url === "/frame") {
    response.writeHead(200, { "content-type": "text/html" }).end("<p>iframe content</p>");
    return;
  }
  response.writeHead(200, { "content-type": "text/html" }).end("<main style='min-height: 2400px'><h1>Fixture page</h1><p>Static content</p><canvas width='100' height='100' style='border: 2px solid black'></canvas><img src='/image.png'><audio src='/audio.mp3'></audio><video src='/video.mp4'></video><iframe src='/frame'></iframe><a href='/document.pdf'>Document</a><script src='/app.js'></script></main>");
});
await new Promise((resolve) => fixtureServer.listen(0, "127.0.0.1", resolve));
const fixtureAddress = fixtureServer.address();
assert.ok(fixtureAddress && typeof fixtureAddress !== "string");
const fixtureUrl = `http://public.test:${fixtureAddress.port}/`;
for (const browserName of ["firefox", "chromium"]) {
  const outputDir = await mkdtemp(join(tmpdir(), `scriptor-render-${browserName}-`));
  try {
    await render(["--output-dir", outputDir, "--url", fixtureUrl, "--browser", browserName, "--max-output-bytes", "1048576", "--max-download-bytes", "1048576"], {
      assertPublic: async () => undefined,
      createPinnedProxy: (limit) => createPinnedProxy(limit, async (host) => {
        if (host === "public.test") return "127.0.0.1";
        throw new Error("web_private_target_refused");
      }),
    });
    assert.match(await readFile(join(outputDir, "proofs/dom.html"), "utf8"), /Fixture page/);
    assert.match(await readFile(join(outputDir, "extractions/page.md"), "utf8"), /SPA loaded/);
    assert.match(await readFile(join(outputDir, "extractions/page.md"), "utf8"), /Lazy loaded/);
    assert.equal(JSON.parse(await readFile(join(outputDir, "provenance.json"), "utf8")).browser, browserName);
    const screenshot = await readFile(join(outputDir, "proofs/screenshot.png"));
    assert.ok(screenshot.length > 0);
    assert.ok(await redPixelsIn(browserName, screenshot) > 100);
    const discoveries = JSON.parse(await readFile(join(outputDir, "discoveries.json"), "utf8"));
    assert.equal(discoveries.length, 5);
    assert.deepEqual(discoveries.map((discovery) => discovery.order), [0, 1, 2, 3, 4]);
  } finally {
    await rm(outputDir, { recursive: true, force: true });
  }
}
const lightpandaOutput = await mkdtemp(join(tmpdir(), "scriptor-render-lightpanda-"));
try {
  await render(["--output-dir", lightpandaOutput, "--url", fixtureUrl, "--browser", "lightpanda", "--max-output-bytes", "1048576", "--max-download-bytes", "1048576"], {
    assertPublic: async () => undefined,
    createPinnedProxy: (limit) => createPinnedProxy(limit, async (host) => {
      if (host === "public.test") return "127.0.0.1";
      throw new Error("web_private_target_refused");
    }),
  });
  assert.match(await readFile(join(lightpandaOutput, "proofs/dom.html"), "utf8"), /Fixture page/);
  assert.match(await readFile(join(lightpandaOutput, "extractions/page.md"), "utf8"), /Fixture page/);
  assert.equal(JSON.parse(await readFile(join(lightpandaOutput, "provenance.json"), "utf8")).browser, "lightpanda");
  await assert.rejects(readFile(join(lightpandaOutput, "proofs/screenshot.png")));
  await assert.rejects(readFile(join(lightpandaOutput, "discoveries.json")));
} finally {
  await rm(lightpandaOutput, { recursive: true, force: true });
}
let privateHits = 0;
const privateServer = createServer((_request, response) => { privateHits += 1; response.end("secret"); });
await new Promise((resolve) => privateServer.listen(0, "127.0.0.1", resolve));
const privateUrl = `http://127.0.0.1:${privateServer.address().port}/`;
const guarded = {
  assertPublic: async (value) => { if (new URL(value).hostname !== "public.test") throw new Error("web_private_target_refused"); },
  createPinnedProxy: (limit) => createPinnedProxy(limit, async (host) => {
    if (host === "public.test") return "127.0.0.1";
    throw new Error("web_private_target_refused");
  }),
};
const hostileServer = createServer((request, response) => {
  const pages = {
    "/subresources": `<p>Readable page</p><a href="http://">bad link</a><img src="${privateUrl}"><img src="/redirect"><iframe src="${privateUrl}"></iframe><script>new WebSocket("ws://public.test:1/"); fetch("${privateUrl}").catch(() => 0)</script>`,
    "/script-navigation": `<p>Readable page</p><script>location.href = "${privateUrl}"</script>`,
    "/script-redirect": `<p>Readable page</p><script>location.href = "/redirect"</script>`,
  };
  if (request.url === "/redirect") response.writeHead(302, { location: privateUrl }).end();
  else if (request.url === "/file") response.writeHead(200, { "content-type": "application/pdf" }).end("%PDF-1.4");
  else response.writeHead(200, { "content-type": "text/html" }).end(pages[request.url]);
});
await new Promise((resolve) => hostileServer.listen(0, "127.0.0.1", resolve));
for (const browserName of ["firefox", "chromium"]) {
  const visit = async (path) => {
    const outputDir = await mkdtemp(join(tmpdir(), "scriptor-render-hostile-"));
    try {
      await render(["--output-dir", outputDir, "--url", `http://public.test:${hostileServer.address().port}${path}`, "--browser", browserName, "--max-output-bytes", "1048576", "--max-download-bytes", "1048576"], guarded);
      return {
        text: await readFile(join(outputDir, "extractions/page.md"), "utf8"),
        provenance: JSON.parse(await readFile(join(outputDir, "provenance.json"), "utf8")),
      };
    } finally {
      await rm(outputDir, { recursive: true, force: true });
    }
  };
  const page = await visit("/subresources");
  assert.match(page.text, /Readable page/, `${browserName} must keep a page whose private resources are blocked`);
  assert.ok(page.provenance.blocked_requests >= 3);
  await assert.rejects(visit("/redirect"), /web_private_target_refused/);
  await assert.rejects(visit("/script-navigation"), /web_private_target_refused/);
  await visit("/script-redirect").then(({ text }) => assert.doesNotMatch(text, /secret/), () => undefined);
  await assert.rejects(visit("/file"), /web_not_a_page/);
}
assert.equal(privateHits, 0, "no request may reach a private server");
for (const server of [privateServer, hostileServer]) {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
}
const failedOutput = await mkdtemp(join(tmpdir(), "scriptor-render-failure-"));
try {
  await assert.rejects(
    render(["--output-dir", failedOutput, "--url", `${fixtureUrl}failure`, "--browser", "firefox", "--max-output-bytes", "1048576", "--max-download-bytes", "1048576"], {
      assertPublic: async () => undefined,
      createPinnedProxy: (limit) => createPinnedProxy(limit, async (host) => {
        if (host === "public.test") return "127.0.0.1";
        throw new Error("web_private_target_refused");
      }),
    }),
    /web_navigation_failed: 503/,
  );
} finally {
  await rm(failedOutput, { recursive: true, force: true });
}
await new Promise((resolve) => fixtureServer.close(resolve));

await new Promise((resolve) => proxyServer.close(resolve));
