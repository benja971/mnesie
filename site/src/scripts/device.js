// Propose d'abord ce qui convient à l'appareil du visiteur. Rien n'est envoyé.
const agent = navigator.userAgent;
const device = /Android/.test(agent) ? 'android' : /Linux|CrOS/.test(agent) ? 'linux' : 'autre';
for (const offer of document.querySelectorAll('[data-device]')) offer.hidden = offer.dataset.device !== device;
