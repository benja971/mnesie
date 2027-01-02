import { createServer as createHttpServer, request as httpRequest } from "node:http";
import { BlockList, connect, isIP } from "node:net";
import { lookup } from "node:dns/promises";
import { networkInterfaces } from "node:os";

const privateNetworks = new BlockList();
for (const [network, prefix] of [
  ["0.0.0.0", 8], ["10.0.0.0", 8], ["100.64.0.0", 10], ["127.0.0.0", 8], ["169.254.0.0", 16],
  ["172.16.0.0", 12], ["192.0.0.0", 24], ["192.0.2.0", 24], ["192.168.0.0", 16], ["198.18.0.0", 15],
  ["198.51.100.0", 24], ["203.0.113.0", 24], ["224.0.0.0", 3],
]) privateNetworks.addSubnet(network, prefix, "ipv4");
for (const [network, prefix] of [
  ["::", 128], ["::1", 128], ["64:ff9b:1::", 48], ["100::", 64], ["2001:db8::", 32],
  ["fc00::", 7], ["fe80::", 10], ["fec0::", 10], ["ff00::", 8],
]) privateNetworks.addSubnet(network, prefix, "ipv6");

const ipv6Groups = (address) => {
  const [head, tail] = new URL(`http://[${address}]/`).hostname.slice(1, -1).split("::");
  const groups = (part) => (part ? part.split(":").map((group) => Number.parseInt(group, 16)) : []);
  const left = groups(head);
  const right = groups(tail);
  return [...left, ...Array(8 - left.length - right.length).fill(0), ...right];
};
// IPv4 address reached through an IPv6 one: compatible, mapped, NAT64 or 6to4.
const embeddedIpv4 = (address) => {
  const groups = ipv6Groups(address);
  const prefix = groups.slice(0, 6).map((group) => group.toString(16)).join(":");
  const isEmbedded = ["0:0:0:0:0:0", "0:0:0:0:0:ffff", "64:ff9b:0:0:0:0"].includes(prefix);
  if (!isEmbedded && groups[0] !== 0x2002) return undefined;
  const [high, low] = isEmbedded ? groups.slice(6) : groups.slice(1, 3);
  return [high >> 8, high & 255, low >> 8, low & 255].join(".");
};
export const privateIp = (value) => {
  const address = value.split("%")[0];
  if (isIP(address) === 4) return privateNetworks.check(address, "ipv4");
  if (isIP(address) !== 6 || privateNetworks.check(address, "ipv6")) return true;
  const ipv4 = embeddedIpv4(address);
  return ipv4 !== undefined && privateNetworks.check(ipv4, "ipv4");
};
// Devices of a home network often have public IPv6 addresses: those that share a
// prefix with this machine are local too.
export const sameNetwork = (value, interfaces = networkInterfaces()) => {
  const address = value.split("%")[0];
  const family = isIP(address) === 4 ? "ipv4" : "ipv6";
  const networks = new BlockList();
  for (const { address: own, cidr, internal } of Object.values(interfaces).flat()) {
    // `::1` widened to a /64 would hold every IPv4 address; privateIp refuses loopback.
    if (internal) continue;
    const local = own.split("%")[0];
    const ownFamily = isIP(local) === 4 ? "ipv4" : "ipv6";
    networks.addAddress(local, ownFamily);
    const prefix = Number(cidr?.split("/")[1] ?? (ownFamily === "ipv4" ? 32 : 128));
    networks.addSubnet(local, ownFamily === "ipv6" ? Math.min(prefix, 64) : prefix, ownFamily);
  }
  return networks.check(address, family);
};
const resolvedTarget = async (hostname, port) => {
  const host = hostname.replace(/^\[|\]$/g, "");
  if (!host || host.toLowerCase() === "localhost" || host.toLowerCase().endsWith(".localhost")) throw new Error("web_private_target_refused");
  const addresses = isIP(host) ? [{ address: host }] : await lookup(host, { all: true, verbatim: true }).catch((error) => { throw new Error(`web_dns_resolution_failed: ${error.code ?? error.message}`); });
  if (!addresses.length || addresses.some(({ address }) => privateIp(address) || sameNetwork(address))) throw new Error("web_private_target_refused");
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error("web_port_refused");
  return addresses[0].address;
};
export const assertPublic = async (value) => {
  const url = new URL(value);
  if (url.protocol !== "http:" && url.protocol !== "https:") throw new Error("web_url_scheme_refused");
  if (url.username || url.password) throw new Error("web_url_credentials_refused");
  await resolvedTarget(url.hostname, Number(url.port || (url.protocol === "https:" ? 443 : 80)));
};
export const createPinnedProxy = async (limit, resolveTarget = resolvedTarget) => {
  let bytes = 0;
  let failure;
  const recordFailure = (error) => { failure ??= error instanceof Error ? error : new Error(String(error)); };
  const reserve = (size) => { bytes += size; if (bytes > limit) throw new Error("web_download_budget_exceeded"); };
  const server = createHttpServer(async (request, response) => {
    try {
      const target = new URL(request.url);
      if (target.protocol !== "http:" && target.protocol !== "ws:") throw new Error("web_proxy_scheme_refused");
      if (target.username || target.password || request.headers.upgrade) throw new Error("web_websocket_refused");
      const port = Number(target.port || 80);
      const ip = await resolveTarget(target.hostname, port);
      const upstream = httpRequest({ host: ip, port, method: request.method, path: `${target.pathname}${target.search}`, headers: { ...request.headers, host: target.host, connection: "close" } }, (upstreamResponse) => {
        response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
        upstreamResponse.on("data", (chunk) => { try { reserve(chunk.length); } catch (error) { recordFailure(error); upstream.destroy(); response.destroy(); } });
        upstreamResponse.on("error", () => response.destroy());
        response.on("close", () => upstreamResponse.destroy());
        upstreamResponse.pipe(response);
      });
      upstream.on("error", () => response.destroy());
      upstream.on("socket", (socket) => socket.on("error", () => response.destroy()));
      request.on("error", () => upstream.destroy());
      response.on("error", () => upstream.destroy());
      request.pipe(upstream);
    } catch (error) { recordFailure(error); response.destroy(); }
  });
  server.on("connect", async (request, client, head) => {
    try {
      const split = request.url.lastIndexOf(":"); if (split < 1) throw new Error("web_proxy_target_refused");
      const host = request.url.slice(0, split); const port = Number(request.url.slice(split + 1));
      const upstream = connect({ host: await resolveTarget(host, port), port });
      upstream.once("connect", () => { client.write("HTTP/1.1 200 Connection Established\r\n\r\n"); if (head.length) upstream.write(head); for (const stream of [client, upstream]) stream.on("data", (chunk) => { try { reserve(chunk.length); } catch (error) { recordFailure(error); client.destroy(); upstream.destroy(); } }); client.pipe(upstream); upstream.pipe(client); });
      upstream.on("error", () => client.destroy());
      client.on("error", () => upstream.destroy());
    } catch (error) { recordFailure(error); client.destroy(); }
  });
  await new Promise((resolve, reject) => { server.once("error", reject); server.listen(0, "127.0.0.1", resolve); });
  const address = server.address(); if (!address || typeof address === "string") throw new Error("proxy address unavailable");
  return { server, address: `http://127.0.0.1:${address.port}`, failure: () => failure };
};
