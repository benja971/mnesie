// L'app web occupait cette adresse avant le site. Son service worker continuerait à la montrer :
// ce fichier, au même chemin, prend sa place, vide son cache puis se retire.
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (event) =>
  event.waitUntil(
    (async () => {
      await Promise.all((await caches.keys()).map((key) => caches.delete(key)));
      const pages = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
      await self.registration.unregister();
      await Promise.all(pages.map((page) => page.navigate(page.url)));
    })(),
  ),
);
