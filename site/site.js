// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later
(function () {
  var root = document.documentElement;

  function keep(key, value) {
    try {
      localStorage.setItem(key, value);
    } catch (e) {
      console.info('Breve: could not save theme preference:', e.message);
    }
  }

  function dark() {
    var set = root.dataset.theme;
    return set ? set === 'dark' : window.matchMedia('(prefers-color-scheme: dark)').matches;
  }

  // Manual figures have dark variants under figures/dark/; missing ones fall back to light.
  function figures() {
    document.querySelectorAll('img[src^="figures/"]').forEach(function (img) {
      var light = img.getAttribute('src').replace('figures/dark/', 'figures/');
      img.onerror = function () { img.onerror = null; img.setAttribute('src', light); };
      img.setAttribute('src', dark() ? light.replace('figures/', 'figures/dark/') : light);
    });
  }

  var mode = document.getElementById('mode');
  function show() {
    var isDark = dark();
    if (mode) {
      mode.setAttribute('aria-pressed', String(isDark));
      mode.setAttribute('aria-label', isDark ? 'Switch to light mode' : 'Switch to dark mode');
    }
    figures();
  }
  if (mode) {
    mode.hidden = false;
    mode.addEventListener('click', function () {
      root.dataset.theme = dark() ? 'light' : 'dark';
      keep('breve-style', root.dataset.theme);
      show();
    });
  }
  show();
  window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', show);

  // Update the front-page News link to point to the newest post.
  var latest = document.getElementById('latest');
  if (latest && window.fetch) {
    fetch('news/index.json').then(function (r) { return r.ok ? r.json() : null; }).then(function (data) {
      var post = data && data.posts && data.posts[0];
      if (!post) return;
      latest.href = post.path;
      document.getElementById('latest-title').textContent = post.title + ' · ' + post.date;
    }).catch(function (e) { console.info('Breve: could not load news:', e.message); });
  }

  // Click-to-enlarge screenshots in feature galleries.
  var shots = document.querySelectorAll('.gallery img.shot');
  if (shots.length && typeof HTMLDialogElement === 'function') {
    var dialog = null;
    var dialogImg = null;
    var dialogCap = null;
    function openLightbox(img) {
      if (!dialog) {
        dialog = document.createElement('dialog');
        dialog.className = 'lightbox';
        var bar = document.createElement('div');
        bar.className = 'lightbox-bar';
        dialogCap = document.createElement('p');
        dialogCap.className = 'lightbox-caption';
        var closeBtn = document.createElement('button');
        closeBtn.type = 'button';
        closeBtn.className = 'lightbox-close';
        closeBtn.textContent = 'Close';
        closeBtn.addEventListener('click', function () { dialog.close(); });
        bar.append(dialogCap, closeBtn);
        dialogImg = document.createElement('img');
        dialog.append(bar, dialogImg);
        dialog.addEventListener('click', function (e) {
          if (e.target === dialog) dialog.close();
        });
        document.body.appendChild(dialog);
      }
      dialogImg.src = img.currentSrc || img.src;
      dialogImg.alt = img.alt || '';
      var fig = img.closest('figure');
      var cap = fig && fig.querySelector('figcaption');
      dialogCap.textContent = cap ? cap.textContent : img.alt || '';
      dialog.showModal();
    }
    shots.forEach(function (img) {
      img.tabIndex = 0;
      img.setAttribute('role', 'button');
      img.addEventListener('click', function () { openLightbox(img); });
      img.addEventListener('keydown', function (e) {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          openLightbox(img);
        }
      });
    });
  }

  // Copy buttons for command blocks on documentation/install pages.
  if (navigator.clipboard && navigator.clipboard.writeText) {
    document.querySelectorAll('.doc pre').forEach(function (pre) {
      var code = pre.querySelector('code');
      if (!code || !pre.parentNode) return;
      var wrap = document.createElement('div');
      wrap.className = 'code-wrap';
      pre.parentNode.insertBefore(wrap, pre);
      wrap.appendChild(pre);
      var btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'copy-btn';
      btn.textContent = 'Copy';
      var timer = null;
      btn.addEventListener('click', function () {
        navigator.clipboard.writeText(code.textContent.trim()).then(function () {
          btn.textContent = 'Copied';
          clearTimeout(timer);
          timer = setTimeout(function () { btn.textContent = 'Copy'; }, 1500);
        }).catch(function (e) { console.info('Breve: could not copy text:', e.message); });
      });
      wrap.appendChild(btn);
    });
  }
})();

// Manual sidebars: active page, scroll spy, section anchors, mobile TOC toggle, and search.
(function () {
  var here = location.pathname.split('/').pop() || 'index.html';
  document.querySelectorAll('aside.sidebar-left a').forEach(function (a) {
    if (a.getAttribute('href') === here) a.setAttribute('aria-current', 'page');
  });

  function spy(links) {
    var pairs = [];
    links.forEach(function (a) {
      var id = (a.getAttribute('href') || '').split('#')[1];
      var target = id && document.getElementById(id);
      if (target) pairs.push([a, target]);
    });
    if (!pairs.length) return;
    function update() {
      var on = pairs[0];
      pairs.forEach(function (p) { if (p[1].getBoundingClientRect().top < 120) on = p; });
      pairs.forEach(function (p) {
        if (p === on) p[0].setAttribute('aria-current', 'location');
        else p[0].removeAttribute('aria-current');
      });
    }
    window.addEventListener('scroll', update, { passive: true });
    update();
  }
  spy(Array.prototype.slice.call(document.querySelectorAll('aside.sidebar-right a')));

  document.querySelectorAll('article section[id] > .inner > .hgroup h2, article section[id] > .inner > .hgroup h3').forEach(function (h) {
    var a = document.createElement('a');
    a.className = 'anchor';
    a.href = '#' + h.closest('section').id;
    a.setAttribute('aria-label', 'Link to this section');
    a.textContent = '#';
    h.appendChild(a);
  });

  var side = document.querySelector('aside.sidebar-left');
  if (!side) return;
  var contents = side.querySelector('.sidebar-contents');

  if (contents) {
    var tocBtn = document.createElement('button');
    tocBtn.type = 'button';
    tocBtn.className = 'toc-toggle';
    tocBtn.setAttribute('aria-expanded', 'false');
    tocBtn.textContent = 'All pages';
    tocBtn.addEventListener('click', function () {
      var open = contents.classList.toggle('open');
      tocBtn.setAttribute('aria-expanded', String(open));
    });
    side.insertBefore(tocBtn, contents);
  }

  if (!window.fetch) return;
  var form = document.createElement('form');
  form.className = 'search';
  form.setAttribute('role', 'search');
  var input = document.createElement('input');
  input.type = 'search';
  input.placeholder = 'Search the manual';
  input.setAttribute('aria-label', 'Search the manual');
  var results = document.createElement('ul');
  results.className = 'results';
  results.hidden = true;
  form.append(input, results);
  side.insertBefore(form, side.firstChild);
  var index = null;
  form.addEventListener('submit', function (e) {
    e.preventDefault();
    var first = results.querySelector('a');
    if (first) location.href = first.href;
  });
  input.addEventListener('input', function () {
    var words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length) { results.hidden = true; if (contents) contents.hidden = false; return; }
    function show() {
      var hits = index.filter(function (e) {
        var hay = (e.title + ' ' + e.text).toLowerCase();
        return words.every(function (w) { return hay.indexOf(w) >= 0; });
      }).slice(0, 20);
      results.textContent = '';
      hits.forEach(function (e) {
        var li = document.createElement('li');
        var a = document.createElement('a');
        a.href = e.url;
        a.textContent = e.title;
        var where = document.createElement('span');
        where.textContent = e.title === e.page ? '' : e.page;
        li.appendChild(a);
        li.appendChild(where);
        results.appendChild(li);
      });
      if (!hits.length) {
        var none = document.createElement('li');
        none.className = 'none';
        none.textContent = 'No matching pages';
        results.appendChild(none);
      }
      results.hidden = false;
      if (contents) contents.hidden = true;
    }
    if (index) return show();
    fetch('search.json').then(function (r) { return r.json(); }).then(function (d) { index = d; show(); })
      .catch(function (e) { console.info('Breve: could not load search index:', e.message); });
  });
})();
