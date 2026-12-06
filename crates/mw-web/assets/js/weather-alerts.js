// Weather alerts: the pill row under the header and the details pop-up.
//
// Loaded at runtime by weather-app.js when the website has Aeris on, so the page HTML
// stays byte-identical to the Go recording (crates/mw-web/tests/byte_diff.rs). The
// wording and selection helpers are pure and dual-exported for node --test; the DOM
// code only runs in the browser. All server text reaches the page through textContent.

const WeatherAlerts = (function () {
  'use strict';

  const MAX_PILLS = 3;
  const REFRESH_MS = 5 * 60 * 1000;
  const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
  const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July',
    'August', 'September', 'October', 'November', 'December'];
  const SECTION_LABELS = [
    ['what', 'What'], ['where', 'Where'], ['when', 'When'],
    ['impacts', 'Impacts'], ['actions', 'What to do'],
  ];

  // ---------------------------------------------------------------------
  // Pure helpers
  // ---------------------------------------------------------------------

  // The first three alerts as pills; the rest behind "+N more".
  function pickVisible(alerts) {
    const list = Array.isArray(alerts) ? alerts : [];
    return { shown: list.slice(0, MAX_PILLS), more: list.slice(MAX_PILLS) };
  }

  function parseTime(value) {
    if (!value) return null;
    const d = new Date(value);
    return isNaN(d.getTime()) ? null : d;
  }

  // Whole calendar days from a to b, in local time.
  function daysApart(a, b) {
    const da = new Date(a.getFullYear(), a.getMonth(), a.getDate());
    const db = new Date(b.getFullYear(), b.getMonth(), b.getDate());
    return Math.round((db - da) / 86400000);
  }

  // "6 AM", "6:30 PM". With words, "noon" and "midnight".
  function clock(d, words) {
    const h = d.getHours();
    const m = d.getMinutes();
    if (words && m === 0 && h === 12) return 'noon';
    if (words && m === 0 && h === 0) return 'midnight';
    const h12 = h % 12 === 0 ? 12 : h % 12;
    const suffix = h < 12 ? 'AM' : 'PM';
    return m === 0 ? `${h12} ${suffix}` : `${h12}:${String(m).padStart(2, '0')} ${suffix}`;
  }

  // "8:00 AM": the issued time always shows its minutes.
  function clockFull(d) {
    const h = d.getHours();
    const h12 = h % 12 === 0 ? 12 : h % 12;
    return `${h12}:${String(d.getMinutes()).padStart(2, '0')} ${h < 12 ? 'AM' : 'PM'}`;
  }

  // Nothing for today, the short weekday within six days, otherwise "Dec 14".
  function shortDay(d, now) {
    const gap = daysApart(now, d);
    if (gap === 0) return '';
    if (gap > 0 && gap < 7) return DAYS[d.getDay()].slice(0, 3);
    return `${MONTHS[d.getMonth()].slice(0, 3)} ${d.getDate()}`;
  }

  function longDate(d) {
    return `${DAYS[d.getDay()]}, ${MONTHS[d.getMonth()]} ${d.getDate()}`;
  }

  function isUpcoming(alert, now) {
    const begins = parseTime(alert.begins_at);
    return begins !== null && begins > now;
  }

  // The pill's time: "until 6 AM Sat", "from Sun noon", "until further notice".
  function pillTime(alert, now) {
    if (isUpcoming(alert, now)) {
      const begins = parseTime(alert.begins_at);
      const day = shortDay(begins, now);
      return `from ${day ? day + ' ' : ''}${clock(begins, true)}`;
    }
    const expires = parseTime(alert.expires_at);
    if (!expires) return 'until further notice';
    const day = shortDay(expires, now);
    return `until ${clock(expires, true)}${day ? ' ' + day : ''}`;
  }

  // The pop-up's time line.
  function timingLine(alert, now, ended) {
    if (ended) return 'This alert has ended';
    const expires = parseTime(alert.expires_at);
    if (isUpcoming(alert, now)) {
      const begins = parseTime(alert.begins_at);
      const until = expires
        ? `until ${clock(expires, false)} ${DAYS[expires.getDay()]}`
        : 'until further notice';
      return `Starts ${clock(begins, false)} ${longDate(begins)}, ${until}`;
    }
    if (!expires) return 'In effect now, until further notice';
    return `In effect now, until ${clock(expires, false)} ${longDate(expires)}`;
  }

  // "National Weather Service Boulder CO" -> "Boulder".
  function officeTown(office) {
    if (!office) return null;
    const town = office
      .replace(/^National Weather Service\s+/, '')
      .replace(/\s+[A-Z]{2}$/, '')
      .trim();
    return town || null;
  }

  // "From the National Weather Service, Boulder · issued 8:00 AM today".
  function sourceLine(alert, now) {
    const town = officeTown(alert.office);
    let line = town
      ? `From the National Weather Service, ${town}`
      : 'From the National Weather Service';
    const issued = parseTime(alert.issued_at);
    if (issued) {
      const gap = daysApart(issued, now);
      const day = gap === 0 ? 'today' : gap === 1 ? 'yesterday' : longDate(issued);
      line += ` · issued ${clockFull(issued)} ${day}`;
    }
    return line;
  }

  // What the row shows, so a refresh re-renders when a pill's wording changes ("from 9 PM"
  // becoming "until …", a day name at midnight) even if the server's list has not.
  function renderSignature(alerts, now) {
    return JSON.stringify(alerts.map((a) => [a, pillTime(a, now)]));
  }

  function levelIcon(level) {
    return level === 'warning' || level === 'watch' ? 'triangle' : 'info';
  }

  // ---------------------------------------------------------------------
  // Browser
  // ---------------------------------------------------------------------

  // One stroke weight for every icon. Constant markup only, never server text.
  const ICONS = {
    triangle: '<path d="M12 3.5 2.5 20h19L12 3.5z"/><path d="M12 10v4.5"/><path d="M12 17.5h.01"/>',
    info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5"/><path d="M12 8h.01"/>',
    chevron: '<path d="m9 6 6 6-6 6"/>',
    back: '<path d="m15 6-6 6 6 6"/>',
    close: '<path d="M6 6l12 12M18 6 6 18"/>',
  };

  function icon(name, className) {
    const span = document.createElement('span');
    span.className = className || 'alert-icon';
    span.setAttribute('aria-hidden', 'true');
    span.innerHTML = '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" '
      + 'stroke="currentColor" stroke-width="2" stroke-linecap="round" '
      + `stroke-linejoin="round">${ICONS[name]}</svg>`;
    return span;
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = text;
    return node;
  }

  function button(className, text) {
    const b = el('button', className, text);
    b.type = 'button';
    return b;
  }

  function paragraphsInto(parent, text) {
    text.split('\n\n').forEach((p) => parent.append(el('p', null, p)));
  }

  const view = {
    row: null,        // the pill row, or null with no alerts
    dialog: null,
    box: null,        // the dialog's scrolling content box
    alerts: [],       // the last list rendered
    signature: null,  // its JSON, to skip identical refreshes
    opener: null,     // the pill that opened the dialog
    mode: null,       // 'alert' | 'list'
    openAlert: null,  // the alert shown, in 'alert' mode
  };

  function buildRow(alerts) {
    const now = new Date();
    const { shown, more } = pickVisible(alerts);
    const row = el('div', 'alert-pills');
    row.setAttribute('role', 'region');
    row.setAttribute('aria-label', 'Weather alerts');
    shown.forEach((alert) => {
      const pill = button(`alert-pill alert-pill--${alert.level}`);
      pill.dataset.alertId = alert.id;
      pill.append(
        icon(levelIcon(alert.level)),
        el('span', 'alert-pill__name', alert.name),
        el('span', 'alert-pill__time', pillTime(alert, now)),
        icon('chevron', 'alert-icon alert-icon--chevron'),
      );
      pill.addEventListener('click', () => openAlert(alert, pill));
      row.append(pill);
    });
    if (more.length) {
      const pill = button('alert-pill alert-pill--more');
      pill.dataset.more = '1';
      pill.append(
        el('span', 'alert-pill__name', `+${more.length} more`),
        icon('chevron', 'alert-icon alert-icon--chevron'),
      );
      pill.addEventListener('click', () => openList(more, pill));
      row.append(pill);
    }
    return row;
  }

  // Replaces the row in place. If the visitor is scrolled past it, the scroll position
  // moves by the change in height so the page does not jump under them.
  function render(alerts) {
    const main = document.querySelector('.weather-main');
    if (!main) return;
    const signature = renderSignature(alerts, new Date());
    if (signature === view.signature) return;
    view.signature = signature;
    view.alerts = alerts;
    const before = view.row ? view.row.offsetHeight : 0;
    const anchor = view.row || main;
    const scrolledPast = window.scrollY > anchor.offsetTop;
    const next = alerts.length ? buildRow(alerts) : null;
    if (view.row) view.row.remove();
    if (next) main.parentNode.insertBefore(next, main);
    view.row = next;
    const after = next ? next.offsetHeight : 0;
    if (scrolledPast && after !== before) window.scrollBy(0, after - before);
    markEnded();
  }

  // An alert that disappears while the visitor is reading it stays open, marked ended.
  function markEnded() {
    if (!view.dialog || !view.dialog.open || view.mode !== 'alert' || !view.openAlert) return;
    if (view.alerts.some((a) => a.id === view.openAlert.id)) return;
    const timing = view.box.querySelector('.alert-dialog__timing');
    if (timing) timing.textContent = timingLine(view.openAlert, new Date(), true);
  }

  function ensureDialog() {
    if (view.dialog) return view.dialog;
    const dialog = el('dialog', 'alert-dialog');
    dialog.setAttribute('aria-labelledby', 'alert-dialog-title');
    // The box fills the dialog, so a click whose target is the dialog itself landed on
    // the backdrop.
    dialog.addEventListener('click', (event) => {
      if (event.target === dialog) dialog.close();
    });
    dialog.addEventListener('close', onClose);
    view.box = el('div', 'alert-dialog__box');
    dialog.append(view.box);
    document.body.append(dialog);
    view.dialog = dialog;
    return dialog;
  }

  function show(opener) {
    const dialog = ensureDialog();
    if (view.opener && view.opener !== opener) view.opener.classList.remove('is-open');
    view.opener = opener;
    opener.classList.add('is-open');
    if (!dialog.open) dialog.showModal();
    view.box.scrollTop = 0;
  }

  // Focus goes back to the pill that opened the pop-up, or to its replacement if the
  // row was re-rendered meanwhile.
  function onClose() {
    const opener = view.opener;
    view.opener = null;
    view.mode = null;
    view.openAlert = null;
    if (!opener) return;
    opener.classList.remove('is-open');
    let target = document.body.contains(opener) ? opener : null;
    if (!target && view.row) {
      target = opener.dataset.more
        ? view.row.querySelector('[data-more]')
        : Array.from(view.row.querySelectorAll('[data-alert-id]'))
          .find((b) => b.dataset.alertId === opener.dataset.alertId) || null;
    }
    if (target) target.focus();
  }

  function closeButton() {
    const b = button('alert-dialog__close');
    b.append(icon('close'), el('span', null, 'Close'));
    b.addEventListener('click', () => view.dialog.close());
    return b;
  }

  // The second, full-width Close at the end of the content; CSS shows it on phones only.
  function wideCloseButton() {
    const b = button('alert-dialog__close-wide', 'Close');
    b.addEventListener('click', () => view.dialog.close());
    return b;
  }

  function title(level, text) {
    const h = el('h2', 'alert-dialog__title');
    h.id = 'alert-dialog-title';
    if (level) h.append(icon(levelIcon(level)));
    h.append(el('span', null, text));
    return h;
  }

  function focusFirstButton() {
    const first = view.box.querySelector('button');
    if (first) first.focus();
  }

  function fillAlert(alert, list) {
    const now = new Date();
    const box = view.box;
    box.replaceChildren();
    box.className = `alert-dialog__box alert-dialog__box--${alert.level}`;

    const top = el('div', 'alert-dialog__top');
    if (list) {
      const back = button('alert-dialog__back');
      back.append(icon('back'), el('span', null, 'Back to all alerts'));
      back.addEventListener('click', () => {
        fillList(list);
        focusFirstButton();
      });
      top.append(back);
    }
    top.append(closeButton());
    box.append(top, title(alert.level, alert.name),
      el('p', 'alert-dialog__timing', timingLine(alert, now, false)));

    const found = SECTION_LABELS.filter(([key]) => alert.sections && alert.sections[key]);
    if (found.length) {
      const dl = el('dl', 'alert-dialog__sections');
      found.forEach(([key, label]) => {
        const dd = el('dd');
        paragraphsInto(dd, alert.sections[key]);
        dl.append(el('dt', null, label), dd);
      });
      box.append(dl);
    } else if (alert.summary) {
      const summary = el('div', 'alert-dialog__summary');
      paragraphsInto(summary, alert.summary);
      box.append(summary);
    }

    const footer = el('div', 'alert-dialog__footer');
    footer.append(el('p', 'alert-dialog__source', sourceLine(alert, now)));
    if (alert.full_text) {
      const toggle = button('alert-dialog__toggle', 'Show the full message');
      toggle.setAttribute('aria-expanded', 'false');
      const full = el('pre', 'alert-dialog__full', alert.full_text);
      full.hidden = true;
      toggle.addEventListener('click', () => {
        const opening = full.hidden;
        full.hidden = !opening;
        toggle.setAttribute('aria-expanded', String(opening));
        toggle.textContent = opening ? 'Hide the full message' : 'Show the full message';
      });
      footer.append(toggle, full);
    }
    box.append(footer, wideCloseButton());
    view.mode = 'alert';
    view.openAlert = alert;
    markEnded();
  }

  function fillList(list) {
    const now = new Date();
    const box = view.box;
    box.replaceChildren();
    box.className = 'alert-dialog__box alert-dialog__box--list';
    const top = el('div', 'alert-dialog__top');
    top.append(closeButton());
    const ul = el('ul', 'alert-dialog__list');
    list.forEach((alert) => {
      const item = button(`alert-dialog__item alert-dialog__item--${alert.level}`);
      item.append(
        icon(levelIcon(alert.level)),
        el('span', 'alert-dialog__item-name', alert.name),
        el('span', 'alert-dialog__item-time', pillTime(alert, now)),
        icon('chevron', 'alert-icon alert-icon--chevron'),
      );
      item.addEventListener('click', () => {
        fillAlert(alert, list);
        box.scrollTop = 0;
        focusFirstButton();
      });
      const li = el('li');
      li.append(item);
      ul.append(li);
    });
    box.append(top, title(null, 'More alerts'), ul, wideCloseButton());
    view.mode = 'list';
    view.openAlert = null;
  }

  function openAlert(alert, opener) {
    ensureDialog();
    fillAlert(alert, null);
    show(opener);
  }

  function openList(list, opener) {
    ensureDialog();
    fillList(list);
    show(opener);
  }

  // Fetches now and every five minutes. A failed fetch keeps the pills already shown.
  // Returns the interval id, or null when the page has no station to ask about.
  function start(options) {
    if (!options.stationId) return null;
    const tick = async () => {
      let data = null;
      try {
        data = await options.fetchAlerts(options.stationId);
      } catch (error) {
        data = null;
      }
      if (!data || !Array.isArray(data.alerts)) {
        console.error('Weather alerts: no usable response; keeping the current pills');
        return;
      }
      render(data.alerts);
    };
    tick();
    return setInterval(tick, REFRESH_MS);
  }

  return {
    MAX_PILLS,
    REFRESH_MS,
    pickVisible,
    pillTime,
    renderSignature,
    timingLine,
    officeTown,
    sourceLine,
    levelIcon,
    start,
  };
})();

if (typeof module !== 'undefined' && module.exports) {
  module.exports = WeatherAlerts;
}
