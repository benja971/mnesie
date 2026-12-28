// Met en avant l'appareil du visiteur. Rien n'est envoyé.
const agent = navigator.userAgent;
const device = /Android/.test(agent) ? 'android' : /Linux|CrOS/.test(agent) ? 'linux' : 'autre';
const mine = document.querySelector(`[data-device="${device === 'autre' ? 'web' : device}"]`);
document.querySelector('.mine').classList.remove('mine');
mine.classList.add('mine');
document.querySelector('[data-for="autre"]').hidden = device !== 'autre';
