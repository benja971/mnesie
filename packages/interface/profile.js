// Un profil dans sa fiche : ses derniers posts, à garder un par un, et ceux déjà gardés.
import { toast } from './actions.js';
import { SEND_STATES } from './adder.js';
import { source } from './app-state.js';
import { day } from './dates.js';
import { h, icon, progress } from './dom.js';
import { addedBy, author, joined, kindOf, length, postName, webLink } from './entry.js';
import { block, entryLink, thumbnail } from './parts.js';

const POST_KINDS = { reel: 'Reel', carousel: 'Carrousel', image: 'Photo' };

const keepButton = (post) => {
  const send = source.state.sends.find(({ entry_id: id }) => id === post.id);
  if (SEND_STATES[send?.state]) return h('span', { class: 'pill', role: 'status' }, progress(SEND_STATES[send.state][1]), 'En cours');
  const again = send?.state === 'failed';
  const button = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      'data-id': `keep-${post.id}`,
      onclick: async () => {
        button.disabled = true;
        try {
          await (again ? source.retry(send) : source.send(post.url));
          toast('Post envoyé, sa fiche arrive');
        } catch (error) {
          button.disabled = false;
          toast(`Pas envoyé : ${error.message}`, { failed: true });
        }
      },
    },
    icon(again ? 'retry' : 'plus', 13),
    again ? 'Relancer' : 'Garder',
  );
  return button;
};

const postTile = (profile, post) => {
  const kept = source.state.entries.find(({ id }) => id === post.id);
  const name = postName(post) ?? `${POST_KINDS[post.kind] ?? 'Post'} sans légende`;
  const picture = post.cover ? h('img', { class: 'thumb', alt: '', loading: 'lazy', decoding: 'async' }) : h('span', { class: 'thumb missing' }, icon('image', 20));
  if (post.cover) source.cover(profile, post).then((url) => url && picture.setAttribute('src', url));
  return h(
    'li',
    {},
    h(
      'a',
      { href: webLink(post.url), target: '_blank', rel: 'noreferrer', title: name },
      picture,
      post.kind === 'reel' && h('span', { class: 'play' }, icon('play', 12)),
      h('span', { class: 'said' }, name),
      h('span', { class: 'meta' }, joined(POST_KINDS[post.kind], post.published_at && day.format(post.published_at * 1000))),
    ),
    kept ? h('a', { class: 'pill on', href: entryLink(kept) }, icon('check', 13), 'Gardé') : keepButton(post),
  );
};

const samePerson = (left, right) => left.handle && left.handle.replace(/^@/, '').toLowerCase() === right.handle?.replace(/^@/, '').toLowerCase();

export const profilePosts = (profile) => {
  if (kindOf(profile) !== 'profile') return null;
  const shown = new Set(profile.posts.map(({ id }) => id));
  const others = source.state.entries.filter((entry) => entry.platform === 'instagram' && kindOf(entry) === 'reel' && samePerson(entry, profile) && !shown.has(entry.id));
  return [
    profile.posts.length > 0 && block(`Derniers posts au ${day.format(profile.captured_at * 1000)}`, h('ul', { class: 'posts' }, profile.posts.map((post) => postTile(profile, post)))),
    others.length > 0 &&
      block('Ses autres posts dans ta bibliothèque', h('ul', { class: 'kept' }, others.map((entry) => h('li', {}, h('a', { href: entryLink(entry) }, thumbnail(entry), h('span', {}, entry.title)))))),
  ];
};

// Sous un post, le nom du compte mène à son profil s'il est gardé.
export const byline = (entry) => {
  const profile = kindOf(entry) === 'reel' && entry.platform === 'instagram' && source.state.entries.find((other) => kindOf(other) === 'profile' && samePerson(entry, other));
  return h('p', { class: 'muted' }, profile ? h('a', { class: 'by', href: entryLink(profile) }, author(entry)) : author(entry), entry.duration_secs && ` · ${length(entry.duration_secs)}`, addedBy(entry) && ` · ${addedBy(entry)}`);
};
