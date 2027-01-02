// Remplace, dans la page, la partie Java de l'app Android.
export const installAndroid = (context) =>
  context.addInitScript(() => {
    const read = (name) => JSON.parse(localStorage.getItem(name) ?? '[]');
    const write = (name, value) => localStorage.setItem(name, JSON.stringify(value));
    const without = (name, id) => write(name, read(name).filter((kept) => kept.id !== id));
    window.MnesieAndroid = {
      pair: (link) => /#pair=v1\.[\w-]+\.[\w-]+\.[\w-]{43}$/.test(link),
      shares: () => localStorage.getItem('shares') ?? '[]',
      shareRead: (id) => without('shares', id),
      readPart: (id, offset, length) => btoa(localStorage.getItem(`file-${id}`).slice(offset, offset + length)),
      keep: (id, envelope) => write('kept', [...read('kept'), { id, envelope }]),
      delivered: (id) => without('kept', id),
      follow: () => localStorage.setItem('followed', 'true'),
      received: (retry) => localStorage.setItem('received', String(retry)),
      insets: () => '{"top":40,"bottom":24}',
      showKeyboard: () => {},
      copy: (text) => {
        localStorage.setItem('copied', text);
        return true;
      },
      tap: () => localStorage.setItem('tapped', 'true'),
      leave: () => localStorage.setItem('left', 'true'),
    };
  });

export const receiveShare = (page, id, text) =>
  page.evaluate(
    (share) => {
      localStorage.setItem('shares', JSON.stringify([share]));
      window.dispatchEvent(new Event('mnesie-share'));
    },
    { id, text },
  );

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
