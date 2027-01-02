// Lecture d'un QR code par la caméra, sans l'envoyer nulle part.
/** @returns {Promise<NonNullable<Window['jsQR']>>} */
const loadReader = () =>
  new Promise((resolve, reject) => {
    if (window.jsQR) return resolve(window.jsQR);
    const script = document.createElement('script');
    script.src = '/vendor/jsqr.js';
    script.onload = () => resolve(/** @type {NonNullable<Window['jsQR']>} */ (window.jsQR));
    script.onerror = reject;
    document.head.append(script);
  });

const LONGEST_SIDE = 800;
const PAUSE = 120;

/**
 * Lit jusqu'à ce que `accept` accepte un code, ou que la vidéo quitte la page.
 * @param {HTMLVideoElement} video
 * @param {(code: string) => unknown} accept
 */
export const scanPairing = async (video, accept) => {
  const read = await loadReader();
  const stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment', width: { ideal: 1280 } } });
  try {
    video.srcObject = stream;
    await video.play();
    const canvas = document.createElement('canvas');
    const context = /** @type {CanvasRenderingContext2D} */ (canvas.getContext('2d', { willReadFrequently: true }));
    while (video.isConnected) {
      const scale = Math.min(1, LONGEST_SIDE / Math.max(video.videoWidth, video.videoHeight));
      canvas.width = Math.round(video.videoWidth * scale);
      canvas.height = Math.round(video.videoHeight * scale);
      if (canvas.width && canvas.height) {
        context.drawImage(video, 0, 0, canvas.width, canvas.height);
        const { data, width, height } = context.getImageData(0, 0, canvas.width, canvas.height);
        const code = read(data, width, height);
        if (code && accept(code.data)) return;
      }
      await new Promise((resolve) => setTimeout(resolve, PAUSE));
    }
  } finally {
    stream.getTracks().forEach((track) => track.stop());
  }
};
