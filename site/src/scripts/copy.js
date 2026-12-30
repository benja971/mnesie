for (const button of document.querySelectorAll('[data-copy]')) {
  if (!navigator.clipboard) break;
  button.hidden = false;
  button.addEventListener('click', async () => {
    await navigator.clipboard.writeText(button.nextElementSibling.textContent.trim());
    button.textContent = 'Copié';
    setTimeout(() => (button.textContent = 'Copier'), 1600);
  });
}
