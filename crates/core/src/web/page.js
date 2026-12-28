(() => {
  if (window.__x_agents) return;
  const x = (window.__x_agents = { items: [] });
  // Mỗi thứ giữ nguyên số của nó qua các lần chụp, nên số cũ vẫn dùng được chừng nào nó còn trên trang.
  const numbers = new WeakMap();
  const number = (el) => { if (!numbers.has(el)) numbers.set(el, x.items.push(el)); return numbers.get(el); };
  const ROLES = new Set(['button', 'link', 'checkbox', 'radio', 'switch', 'tab', 'menuitem', 'menuitemcheckbox',
    'menuitemradio', 'option', 'combobox', 'textbox', 'searchbox', 'slider', 'spinbutton', 'treeitem']);
  const squeeze = (s, max = 120) => {
    s = (s || '').replace(/\s+/g, ' ').trim();
    return s.length > max ? s.slice(0, max) + '…' : s;
  };
  const visible = (el) => {
    if (el.checkVisibility && !el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return false;
    const r = el.getBoundingClientRect();
    return (r.width > 0 && r.height > 0) || getComputedStyle(el).display === 'contents';
  };
  const pointer = (el) => getComputedStyle(el).cursor === 'pointer';
  const usable = (el) => {
    const tag = el.localName;
    if (tag === 'input') return el.type !== 'hidden';
    if (tag === 'button' || tag === 'select' || tag === 'textarea' || tag === 'summary') return true;
    if (tag === 'a') return el.hasAttribute('href') || pointer(el);
    if (ROLES.has(el.getAttribute('role'))) return true;
    if (el.isContentEditable && !(el.parentElement && el.parentElement.isContentEditable)) return true;
    if (el.hasAttribute('onclick') || el.tabIndex >= 0) return tag !== 'body' && tag !== 'iframe';
    return !!el.parentElement && pointer(el) && !pointer(el.parentElement);
  };
  const kind = (el) => {
    const role = el.getAttribute('role');
    if (role) return role;
    const tag = el.localName;
    if (tag === 'a') return 'link';
    if (tag === 'select') return 'select';
    if (tag === 'textarea' || el.isContentEditable) return 'textbox';
    if (tag === 'input') {
      if (['checkbox', 'radio', 'file', 'range'].includes(el.type)) return el.type;
      return ['submit', 'button', 'reset', 'image'].includes(el.type) ? 'button' : 'textbox';
    }
    return tag === 'button' || tag === 'summary' ? 'button' : 'clickable';
  };
  const name = (el) => {
    const by = el.getAttribute('aria-labelledby');
    const labelled = by && by.split(/\s+/).map((id) => el.getRootNode().getElementById?.(id)?.textContent).join(' ');
    const label = el.labels && el.labels.length ? [...el.labels].map((l) => l.innerText).join(' ') : '';
    const button = el.localName === 'input' && kind(el) === 'button' ? el.value : '';
    const field = ['input', 'select', 'textarea'].includes(el.localName);
    const inner = field ? '' : el.innerText || el.querySelector('img[alt]')?.alt || el.querySelector('svg title')?.textContent;
    return squeeze(el.getAttribute('aria-label') || labelled || label || button || inner || el.placeholder || el.title || el.name || el.id);
  };
  const state = (el) => {
    const out = [];
    const k = kind(el);
    if (el.localName === 'select') out.push(`= "${squeeze(el.selectedOptions[0]?.text, 60)}"`,
      `options: ${squeeze([...el.options].map((o) => o.text.trim()).join(' | '), 200)}`);
    else if (k === 'textbox' || k === 'searchbox' || k === 'combobox' || k === 'range') {
      const v = el.type === 'password' ? (el.value ? '••••' : '') : el.value ?? el.innerText;
      if (v) out.push(`= "${squeeze(v, 80)}"`);
    }
    if (el.checked === true || el.getAttribute('aria-checked') === 'true') out.push('checked');
    if (el.getAttribute('aria-selected') === 'true') out.push('selected');
    const open = el.getAttribute('aria-expanded');
    if (open) out.push(open === 'true' ? 'expanded' : 'collapsed');
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') out.push('disabled');
    if (el.getRootNode().activeElement === el) out.push('focused');
    return out.length ? ' ' + out.join(', ') : '';
  };
  // `from`: chỉ phần này của trang. `only`: bỏ chữ, chỉ liệt kê thứ dùng được.
  x.snapshot = (from, only, diff) => {
    const start = from ? pick(from) : null;
    x.items.forEach((el, i) => { if (el && !el.isConnected) x.items[i] = null; });
    const lines = [];
    let text = '';
    let cut = false;
    const flush = () => {
      const t = squeeze(text, 400);
      if (t && !only) lines.push(t);
      text = '';
    };
    const walk = (node) => {
      if (lines.length > 600) { cut = true; return; }
      if (node.nodeType === 3) {
        // Chữ của nhãn đã nằm trong tên của ô, không cần nói hai lần.
        const c = node.parentElement?.closest('label')?.control;
        if (!c || !visible(c)) text += node.nodeValue;
        return;
      }
      if (node.nodeType !== 1 || ['script', 'style', 'noscript', 'template'].includes(node.localName)) return;
      if (!visible(node)) return;
      const heading = /^h[1-6]$/.exec(node.localName);
      if (usable(node)) {
        flush();
        // Thẻ bấm được mà bên trong còn nút khác: in cả hai.
        const nested = kind(node) === 'clickable' && [...node.querySelectorAll('a[href],button,input,select,textarea,[role=button]')].some(visible);
        lines.push(`[${number(node)}] ${kind(node)} "${nested ? '' : name(node)}"${state(node)}`);
        if (nested) children(node);
        flush();
        return;
      }
      if (heading) {
        flush();
        text = '#'.repeat(+node.localName[1]) + ' ';
        children(node);
        flush();
        return;
      }
      if (node.localName === 'img') { if (node.alt) text += ` (image: ${squeeze(node.alt, 60)}) `; return; }
      if (node.localName === 'iframe') {
        flush();
        let doc = null;
        try { doc = node.contentDocument; } catch {}
        if (doc && doc.body) walk(doc.body); else if (node.src) lines.push(`(frame from ${squeeze(node.src, 80)})`);
        return;
      }
      const block = !/^(inline|contents)/.test(getComputedStyle(node).display);
      if (block) flush();
      else text += ' ';
      children(node);
      if (block) flush();
    };
    const children = (node) => {
      const slot = node.localName === 'slot' ? node.assignedNodes() : [];
      for (const c of slot.length ? slot : (node.shadowRoot || node).childNodes) walk(c);
    };
    const root = start || document.body || document.documentElement;
    if (!root) return `${location.href}\n\n(page is still loading, take the snapshot again)`;
    walk(root);
    flush();
    if (cut) lines.push('(page is longer, cut here)');
    if (!start && !only) {
      const old = x.last;
      x.last = lines.slice();
      if (diff && old) {
        const count = (list) => { const m = new Map(); for (const l of list) m.set(l, (m.get(l) || 0) + 1); return m; };
        const minus = (list, m) => list.filter((l) => { const n = m.get(l) || 0; if (n) m.set(l, n - 1); return !n; });
        const plus = minus(lines, count(old)), gone = minus(old, count(lines));
        if (plus.length + gone.length < lines.length) {
          const cut = (list, sign) => list.slice(0, 80).map((l) => sign + l).concat(list.length > 80 ? [`(${list.length - 80} more)`] : []);
          return `${document.title}\n${location.href}\n\n` + (plus.length + gone.length ? [...cut(gone, '- '), ...cut(plus, '+ ')].join('\n') : '(nothing changed)');
        }
      }
    }
    const more = document.documentElement.scrollHeight - innerHeight - scrollY;
    return `${document.title}\n${location.href}\n\n${lines.join('\n')}` + (more > 50 ? `\n\n(scrolled at ${Math.round(scrollY)}, ${Math.round(more)} px more below)` : '');
  };
  // Mọi phần tử, kể cả trong shadow root và khung cùng nguồn.
  const each = function* (root) {
    for (const el of root.querySelectorAll('*')) {
      yield el;
      if (el.shadowRoot) yield* each(el.shadowRoot);
      if (el.localName === 'iframe') { let d = null; try { d = el.contentDocument; } catch {} if (d) yield* each(d); }
    }
  };
  // Số trong snapshot, bộ chọn CSS, XPath, hoặc: text=  label=  placeholder=  testid=  role=button Tên
  const search = (want) => {
    const m = /^(text|label|placeholder|testid|role|css|xpath)=([^]*)$/.exec(want);
    const how = m ? m[1] : /^\(?\.?\//.test(want) ? 'xpath' : 'css', what = m ? m[2].trim() : want;
    const low = what.toLowerCase(), same = (s) => (s || '').replace(/\s+/g, ' ').trim().toLowerCase();
    if (how === 'xpath') {
      const r = document.evaluate(what, document, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
      return Array.from({ length: r.snapshotLength }, (_, i) => r.snapshotItem(i)).filter((e) => e.nodeType === 1);
    }
    if (how === 'css') { const quick = [...document.querySelectorAll(what)]; if (quick.length) return quick; }
    const all = [...each(document)];
    if (how === 'css') { return all.filter((e) => e.matches(what)); }
    if (how === 'placeholder') return all.filter((e) => same(e.placeholder).includes(low));
    if (how === 'testid') return all.filter((e) => ['data-testid', 'data-test-id', 'data-test', 'data-cy'].some((a) => e.getAttribute(a) === what));
    if (how === 'label') return all.filter((e) => ['input', 'select', 'textarea'].includes(e.localName) && same(name(e)).includes(low));
    const best = (list, of) => { const exact = list.filter((e) => same(of(e)) === low); return exact.length ? exact : list.filter((e) => same(of(e)).includes(low)); };
    if (how === 'role') {
      const [role, ...rest] = low.split(/\s+/), wanted = rest.join(' ').replace(/^"|"$/g, '');
      const list = all.filter((e) => usable(e) && kind(e) === role || e.getAttribute('role') === role || (role === 'heading' && /^h[1-6]$/.test(e.localName)));
      if (!wanted) return list;
      const exact = list.filter((e) => same(name(e)) === wanted);
      return exact.length ? exact : list.filter((e) => same(name(e)).includes(wanted));
    }
    // Chữ: thứ bấm được trước, rồi tới thẻ nhỏ nhất chứa chữ đó.
    const can = best(all.filter((e) => usable(e) && visible(e)), name);
    if (can.length) return can;
    const has = all.filter((e) => e.localName !== 'script' && e.localName !== 'style' && same(e.innerText).includes(low));
    return has.filter((e) => ![...e.children].some((c) => has.includes(c)));
  };
  const pick = (n) => {
    if (!/^\d+$/.test(n)) {
      let found;
      try { found = search(String(n)); } catch (e) { throw new Error(`Bad selector ${n}`); }
      const el = found.find(visible) || found[0];
      if (!el) throw new Error(`Nothing matches ${n}`);
      return el;
    }
    const el = x.items[n - 1];
    if (el === undefined) throw new Error(`No item ${n}. Take a new snapshot`);
    if (!el || !el.isConnected) throw new Error(`Item ${n} is gone from the page. Take a new snapshot`);
    return el;
  };
  x.element = pick;
  /// Điểm giữa phần tử theo toạ độ của trang ngoài cùng.
  x.point = (n) => {
    const el = pick(n);
    if (el.disabled) throw new Error(`Item ${n} is disabled`);
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    const r = [...el.getClientRects()].find((r) => r.width > 0 && r.height > 0) || el.getBoundingClientRect();
    if (!r.width || !r.height) throw new Error(`Item ${n} is not visible`);
    let [px, py] = [r.left + r.width / 2, r.top + r.height / 2];
    const root = el.getRootNode();
    const hit = (root.elementFromPoint ? root : el.ownerDocument).elementFromPoint(px, py);
    if (hit && !el.contains(hit) && !hit.contains(el) && !(el.labels && [...el.labels].some((l) => l.contains(hit)))) {
      const what = squeeze(hit.innerText || hit.className?.toString() || '', 60);
      throw new Error(`Item ${n} is covered by <${hit.localName}> "${what}". Close or scroll it away first`);
    }
    for (let w = el.ownerDocument.defaultView; w !== window && w.frameElement; w = w.parent) {
      const f = w.frameElement.getBoundingClientRect();
      px += f.left; py += f.top;
    }
    return [px, py];
  };
  x.choose = (n, text) => {
    const el = pick(n);
    const wanted = text.trim().toLowerCase();
    const all = [...el.options];
    const found = all.find((o) => o.text.trim().toLowerCase() === wanted || o.value === text) || all.find((o) => o.text.toLowerCase().includes(wanted));
    if (!found) throw new Error(`No option "${text}". Options: ${all.map((o) => o.text.trim()).join(' | ')}`);
    el.value = found.value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return found.text.trim();
  };
  x.clear = (n) => {
    const el = pick(n);
    el.focus();
    if (el.select && el.type !== 'number') el.select();
    else if (el.isContentEditable) {
      const range = el.ownerDocument.createRange();
      range.selectNodeContents(el);
      const s = el.ownerDocument.getSelection();
      s.removeAllRanges();
      s.addRange(range);
    } else if ('value' in el) {
      const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value')?.set;
      set ? set.call(el, '') : (el.value = '');
    }
  };
  x.kind = (n) => pick(n).localName;
  x.count = (n) => search(String(n)).length;
  x.seen = (n) => { try { return visible(pick(n)); } catch (e) { if (/^Bad/.test(e.message)) throw e; return false; } };
  x.get = (what, n, attr) => {
    const el = pick(n), r = el.getBoundingClientRect();
    if (what === 'text') return el.innerText ?? el.textContent;
    if (what === 'html') return el.outerHTML;
    if (what === 'value') return el.type === 'password' ? '••••' : el.value ?? '';
    if (what === 'box') return [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 10) / 10).join(' ');
    if (what === 'attr') return el.getAttribute(attr);
    if (what === 'style') return getComputedStyle(el).getPropertyValue(attr);
    throw new Error(`Unknown property ${what}`);
  };
  x.is = (what, n) => {
    if (what === 'visible') return x.seen(n);
    const el = pick(n);
    if (what === 'enabled') return !el.disabled && el.getAttribute('aria-disabled') !== 'true';
    if (what === 'checked') return el.checked ?? el.getAttribute('aria-checked') === 'true';
    if (what === 'focused') return el.getRootNode().activeElement === el;
    throw new Error(`Unknown state ${what}`);
  };
  x.focus = (n) => { pick(n).focus(); };
  x.view = (n) => { pick(n).scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); };
  x.scroll = (n, by) => { const el = pick(n); el.scrollBy({ top: by, behavior: 'instant' }); return Math.round(el.scrollTop); };
  x.rect = (n) => { x.view(n); const r = pick(n).getBoundingClientRect(); return [r.x + scrollX, r.y + scrollY, r.width, r.height]; };
  // Khung tô quanh phần tử, không đụng vào trang.
  const mark = (el, text, ms) => {
    const r = el.getBoundingClientRect(), d = document.createElement('div');
    d.dataset.xAgents = '';
    d.style.cssText = `all:initial;position:fixed;z-index:2147483647;pointer-events:none;box-sizing:border-box;left:${r.x - 2}px;top:${r.y - 2}px;width:${r.width + 4}px;height:${r.height + 4}px;border:2px solid #e0483e;border-radius:4px`;
    if (text) { const t = document.createElement('span'); t.textContent = text; t.style.cssText = `all:initial;position:absolute;left:-2px;top:${r.y > 16 ? -16 : 0}px;font:bold 11px/14px system-ui,sans-serif;color:#fff;background:#e0483e;padding:0 4px;border-radius:3px`; d.append(t); }
    document.documentElement.append(d);
    if (ms) setTimeout(() => d.remove(), ms);
  };
  x.highlight = (n) => { x.view(n); mark(pick(n), '', 4000); };
  x.labels = (on) => {
    document.querySelectorAll('div[data-x-agents]').forEach((d) => d.remove());
    if (!on) return 0;
    if (!x.items.length) x.snapshot();
    x.items.forEach((el, i) => { if (!el) return; const r = el.getBoundingClientRect(); if (el.isConnected && el.ownerDocument === document && r.bottom > 0 && r.top < innerHeight && r.width && visible(el)) mark(el, String(i + 1)); });
    return x.items.length;
  };
  x.has = (text) => (document.body?.innerText || '').toLowerCase().includes(text.toLowerCase());
})();
