// Le geste de côté qui change de page sur le téléphone. Le navigateur garde le défilement
// vertical : dès qu'il s'en charge, il annule le geste ici.

// Android réserve les bords de l'écran à son geste retour.
const EDGE = 30;
// Moins que la distance à partir de laquelle Android fait défiler la page (8 px).
const START = 6;
const RECENT = 80;
// La barre reste en place, les autres ont leur propre geste horizontal.
const EXCLUDED = '.tabs, [data-strip], input, textarea, select';

/** `start(step)` commence un glissement vers la page de droite (1) ou de gauche (-1). */
export const listenToSwipes = (canSwipe, start) => {
  let touch = null;

  // La vitesse du doigt juste avant qu'il se lève : s'il s'est arrêté, elle est nulle.
  const speed = (now) => {
    const recent = touch.points.filter(({ time }) => now - time < RECENT);
    if (recent.length < 2) return 0;
    const [first, last] = [recent[0], recent.at(-1)];
    return (last.x - first.x) / Math.max(1, last.time - first.time);
  };

  document.addEventListener('pointerdown', ({ isPrimary, pointerType, pointerId, target, clientX: x, clientY: y, timeStamp: time }) => {
    if (!isPrimary || pointerType !== 'touch') return;
    touch = null;
    if (x < EDGE || x > innerWidth - EDGE) return;
    if (!target.closest('.shell') || target.closest(EXCLUDED) || !canSwipe()) return;
    touch = { id: pointerId, x, y, points: [{ x, time }], swipe: null };
  });

  document.addEventListener('pointermove', ({ pointerId, clientX: x, clientY: y, timeStamp: time }) => {
    if (touch?.id !== pointerId) return;
    if (!touch.swipe) {
      const [across, down] = [Math.abs(x - touch.x), Math.abs(y - touch.y)];
      if (Math.max(across, down) < START) return;
      if (across <= down || !canSwipe()) {
        touch = null;
        return;
      }
      const step = x < touch.x ? 1 : -1;
      touch.swipe = start(step);
      // La page part de sa place, sans sauter. Un téléphone lent regroupe les mouvements : le
      // premier peut déjà avoir traversé l'écran, et ce chemin compte.
      touch.x -= step * START;
    }
    touch.points.push({ x, time });
    touch.swipe.move(x - touch.x);
  });

  // Sans cela, le navigateur ferait défiler la page et annulerait le geste. L'interdire par
  // `touch-action` lui ferait ignorer le toucher qui suit.
  document.addEventListener('touchmove', (event) => touch?.swipe && event.cancelable && event.preventDefault(), { passive: false });

  document.addEventListener('pointerup', ({ pointerId, clientX: x, timeStamp: time }) => {
    if (touch?.id !== pointerId) return;
    // Sur un téléphone lent, la fin du chemin n'arrive qu'ici, sans `pointermove`.
    if (touch.swipe && x !== touch.points.at(-1).x) {
      touch.points.push({ x, time });
      touch.swipe.move(x - touch.x);
    }
    touch.swipe?.release(speed(time));
    touch = null;
  });

  document.addEventListener('pointercancel', ({ pointerId }) => {
    if (touch?.id !== pointerId) return;
    touch.swipe?.move(0);
    touch.swipe?.release(0);
    touch = null;
  });
};
