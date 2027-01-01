(() => {
  const $ = (selector, root = document) => root.querySelector(selector);
  const language = $('[data-language]');
  // Local copies also work when a browser cannot serve a directory index.
  if (location.protocol === 'file:') language.href += 'index.html';
  const scenes = JSON.parse($('#scenes').textContent);
  const viewer = $('#gallery');
  const photo = $('.photo');
  const thumbs = Array.from(document.querySelectorAll('.thumbs button'));
  const movie = $('#movie');
  let active = 0;
  function show(index) {
    active = (index + scenes.length) % scenes.length;
    const entry = scenes[active];
    const url = $('img', thumbs[active]).src;
    photo.href = url;
    for (const img of [$('#current'), $('img', viewer)]) {
      img.src = url;
      img.alt = entry.alt;
    }
    $('.notes h3').textContent = $('.tools span', viewer).textContent = entry.title;
    $('.notes p').textContent = entry.caption;
    document.querySelectorAll('.number').forEach(node => {
      node.textContent = String(active + 1).padStart(2,'0') + ' / ' + String(scenes.length).padStart(2,'0');
    });
    thumbs.forEach((thumb, i) => thumb.setAttribute('aria-pressed', String(i === active)));
  }
  thumbs.forEach((thumb, i) => thumb.addEventListener('click', () => show(i)));
  document.querySelectorAll('[data-step]').forEach(arrow => {
    arrow.addEventListener('click', () => show(active + Number(arrow.dataset.step)));
  });
  function arrowKeys(event) {
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
      event.preventDefault();
      show(active + (event.key === 'ArrowRight' ? 1 : -1));
      if (thumbs.includes(event.target)) thumbs[active].focus();
    }
  }
  $('#world').addEventListener('keydown', arrowKeys);
  viewer.addEventListener('keydown', arrowKeys);
  // Leave vertical scrolling and pinch-to-zoom to the browser.
  for (const target of [photo, $('img', viewer)]) {
    let start = null;
    target.addEventListener('pointerdown', event => {
      start = event.isPrimary && event.pointerType === 'touch' ? event : null;
    });
    target.addEventListener('pointercancel', () => { start = null; });
    target.addEventListener('pointerup', event => {
      if (!start || start.pointerId !== event.pointerId) return;
      const dx = event.clientX - start.clientX;
      const dy = event.clientY - start.clientY;
      start = null;
      if (Math.abs(dx) < Math.max(46, Math.abs(dy) * 2)) return;
      show(active + (dx < 0 ? 1 : -1));
      if (target === photo) skipClickUntil = performance.now() + 360;
    });
  }
  let skipClickUntil = 0;
  photo.addEventListener('click', event => {
    if (event.detail && performance.now() < skipClickUntil) {
      event.preventDefault();
      return;
    }
    if (!viewer.showModal || event.metaKey || event.ctrlKey || event.shiftKey) return;
    event.preventDefault();
    show(active);
    viewer.showModal();
  });
  for (const panel of document.querySelectorAll('dialog')) {
    $('.close', panel).addEventListener('click', () => panel.close());
    panel.addEventListener('click', event => {
      if (event.target !== panel) return;
      const r = panel.getBoundingClientRect();
      if (event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom) panel.close();
    });
  }
  if (movie) {
    const video = $('video', movie);
    $('.clip').addEventListener('click', event => {
      if (!movie.showModal || event.metaKey || event.ctrlKey || event.shiftKey) return;
      event.preventDefault();
      movie.showModal();
      video.play().catch(() => {});
    });
    movie.addEventListener('close', () => video.pause());
  }
})();
