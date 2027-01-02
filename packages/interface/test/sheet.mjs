// Ce que la feuille de partage laisse voir, dans un navigateur ou dans un vrai Android.
/** Ce qui dépasse, sous l'heure ou sous le clavier, même après avoir fait défiler la feuille de partage. */
export const outOfReach = (page) =>
  page.evaluate(() => {
    const sheet = document.querySelector('.sheet');
    const clock = parseFloat(document.documentElement.style.getPropertyValue('--top'));
    const isInside = (part) => {
      const { top, bottom } = part.getBoundingClientRect();
      return top >= clock && bottom <= innerHeight;
    };
    const hidden = [...sheet.querySelectorAll('h1, textarea, .setting strong, .switch, .chip, .primary')].filter((part) => {
      part.scrollIntoView({ block: 'nearest' });
      return !isInside(part);
    });
    return [...(isInside(sheet) ? [] : [sheet]), ...hidden].map((part) => part.textContent || part.className);
  });

/** Le curseur est supposé à la fin de la note, sur sa dernière ligne. */
export const isCaretVisible = (note) =>
  note.evaluate((field) => {
    const [border, padding, line, letter] = ['borderBottomWidth', 'paddingBottom', 'lineHeight', 'fontSize'].map((name) => parseFloat(getComputedStyle(field)[name]));
    const box = field.getBoundingClientRect();
    const sheet = field.closest('.sheet').getBoundingClientRect();
    const below = field.scrollHeight - field.clientHeight - field.scrollTop;
    const bottom = box.bottom - border - padding + below - (line - letter) / 2;
    return bottom - letter >= Math.max(sheet.top, box.top) && bottom <= Math.min(innerHeight, sheet.bottom, box.bottom);
  });
