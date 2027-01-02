// Les dates telles que l'app les dit : « Hier », « Il y a 5 min », « Cette semaine ».
const time = new Intl.DateTimeFormat('fr', { hour: '2-digit', minute: '2-digit' });
export const day = new Intl.DateTimeFormat('fr', { day: 'numeric', month: 'short' });
const month = new Intl.DateTimeFormat('fr', { month: 'long', year: 'numeric' });

/** @param {Date} date */
export const daysAgo = (date) => {
  /** @param {Date} value */
  const midnight = (value) => new Date(value.getFullYear(), value.getMonth(), value.getDate()).getTime();
  return Math.round((midnight(new Date()) - midnight(date)) / 86_400_000);
};
/** @param {number} seconds */
export const dayGroup = (seconds) => {
  const date = new Date(seconds * 1000);
  const days = daysAgo(date);
  if (days <= 0) return "Aujourd'hui";
  if (days === 1) return 'Hier';
  if (days < 7) return 'Cette semaine';
  const name = month.format(date);
  return name[0].toUpperCase() + name.slice(1);
};
/** @param {number} seconds */
export const moment = (seconds) => {
  const date = new Date(seconds * 1000);
  const minutes = Math.floor((Date.now() - date.getTime()) / 60_000);
  if (minutes < 1) return "À l'instant";
  if (minutes < 60) return `Il y a ${minutes} min`;
  const days = daysAgo(date);
  if (days <= 0) return time.format(date);
  return days === 1 ? `Hier, ${time.format(date)}` : day.format(date);
};
