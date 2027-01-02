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
