const { test } = require('node:test');
const assert = require('node:assert');
const alerts = require('./weather-alerts.js');

// Local-time constructors keep these independent of the machine's time zone.
// 5 December 2026 is a Saturday.
const at = (y, mo, d, h, mi = 0) => new Date(y, mo - 1, d, h, mi);
const iso = (date) => date.toISOString();
const NOW = at(2026, 12, 5, 9);

const sample = (n) => Array.from({ length: n }, (_, i) => ({ id: `a${i}`, level: 'warning' }));

test('up to three pills and a count of the rest', () => {
  for (const [n, shown, more] of [[0, 0, 0], [1, 1, 0], [3, 3, 0], [4, 3, 1], [7, 3, 4]]) {
    const pick = alerts.pickVisible(sample(n));
    assert.strictEqual(pick.shown.length, shown, `${n} alerts: shown`);
    assert.strictEqual(pick.more.length, more, `${n} alerts: more`);
  }
});

test('the pills keep the server order', () => {
  const pick = alerts.pickVisible(sample(5));
  assert.deepStrictEqual(pick.shown.map((a) => a.id), ['a0', 'a1', 'a2']);
  assert.deepStrictEqual(pick.more.map((a) => a.id), ['a3', 'a4']);
});

test('a missing list is no pills', () => {
  assert.deepStrictEqual(alerts.pickVisible(undefined), { shown: [], more: [] });
});

test('an alert in effect reads "until"', () => {
  const sameDay = { begins_at: iso(at(2026, 12, 5, 6)), expires_at: iso(at(2026, 12, 5, 18)) };
  assert.strictEqual(alerts.pillTime(sameDay, NOW), 'until 6 PM');
  const halfPast = { begins_at: null, expires_at: iso(at(2026, 12, 5, 18, 30)) };
  assert.strictEqual(alerts.pillTime(halfPast, NOW), 'until 6:30 PM');
});

test('"until" across midnight names the next day', () => {
  const late = at(2026, 12, 5, 23);
  const a = { begins_at: null, expires_at: iso(at(2026, 12, 6, 1)) };
  assert.strictEqual(alerts.pillTime(a, late), 'until 1 AM Sun');
  const midnight = { begins_at: null, expires_at: iso(at(2026, 12, 6, 0)) };
  assert.strictEqual(alerts.pillTime(midnight, NOW), 'until midnight Sun');
});

test('"until" a week or more away names the date', () => {
  const a = { begins_at: null, expires_at: iso(at(2026, 12, 14, 6)) };
  assert.strictEqual(alerts.pillTime(a, NOW), 'until 6 AM Dec 14');
});

test('an alert that has not begun reads "from"', () => {
  const tomorrowNoon = { begins_at: iso(at(2026, 12, 6, 12)), expires_at: iso(at(2026, 12, 7, 18)) };
  assert.strictEqual(alerts.pillTime(tomorrowNoon, NOW), 'from Sun noon');
  const tonight = { begins_at: iso(at(2026, 12, 5, 21)), expires_at: null };
  assert.strictEqual(alerts.pillTime(tonight, NOW), 'from 9 PM');
});

test('no end time reads "until further notice"', () => {
  assert.strictEqual(alerts.pillTime({ begins_at: null, expires_at: null }, NOW), 'until further notice');
});

test('the pop-up timing line', () => {
  const now = { begins_at: iso(at(2026, 12, 5, 6)), expires_at: iso(at(2026, 12, 6, 6)) };
  assert.strictEqual(alerts.timingLine(now, NOW, false), 'In effect now, until 6 AM Sunday, December 6');
  const later = { begins_at: iso(at(2026, 12, 7, 12)), expires_at: iso(at(2026, 12, 8, 18)) };
  assert.strictEqual(alerts.timingLine(later, NOW, false), 'Starts 12 PM Monday, December 7, until 6 PM Tuesday');
  const open = { begins_at: null, expires_at: null };
  assert.strictEqual(alerts.timingLine(open, NOW, false), 'In effect now, until further notice');
  assert.strictEqual(alerts.timingLine(now, NOW, true), 'This alert has ended');
});

test('the office town drops the agency and the state', () => {
  assert.strictEqual(alerts.officeTown('National Weather Service Boulder CO'), 'Boulder');
  assert.strictEqual(alerts.officeTown('National Weather Service Grand Junction CO'), 'Grand Junction');
  assert.strictEqual(alerts.officeTown(null), null);
});

test('the source line', () => {
  const office = 'National Weather Service Boulder CO';
  assert.strictEqual(
    alerts.sourceLine({ office, issued_at: iso(at(2026, 12, 5, 8)) }, NOW),
    'From the National Weather Service, Boulder · issued 8:00 AM today'
  );
  assert.strictEqual(
    alerts.sourceLine({ office, issued_at: iso(at(2026, 12, 4, 21, 15)) }, NOW),
    'From the National Weather Service, Boulder · issued 9:15 PM yesterday'
  );
  assert.strictEqual(
    alerts.sourceLine({ office, issued_at: iso(at(2026, 12, 3, 8)) }, NOW),
    'From the National Weather Service, Boulder · issued 8:00 AM Thursday, December 3'
  );
  assert.strictEqual(alerts.sourceLine({ office: null, issued_at: null }, NOW), 'From the National Weather Service');
});

test('warnings and watches get the triangle, the rest the circled i', () => {
  assert.strictEqual(alerts.levelIcon('warning'), 'triangle');
  assert.strictEqual(alerts.levelIcon('watch'), 'triangle');
  assert.strictEqual(alerts.levelIcon('advisory'), 'info');
  assert.strictEqual(alerts.levelIcon('statement'), 'info');
});

test('the render signature changes when a pill\'s wording does, with the same list', () => {
  const upcoming = [{ id: 'a', level: 'watch', name: 'Flood Watch', begins_at: iso(at(2026, 12, 5, 21)), expires_at: null }];
  const before = alerts.renderSignature(upcoming, at(2026, 12, 5, 20));
  assert.strictEqual(alerts.renderSignature(upcoming, at(2026, 12, 5, 20, 30)), before, 'still "from 9 PM"');
  assert.notStrictEqual(alerts.renderSignature(upcoming, at(2026, 12, 5, 21, 5)), before, 'now in effect');
  const tomorrow = [{ id: 'b', level: 'warning', name: 'W', begins_at: null, expires_at: iso(at(2026, 12, 6, 6)) }];
  assert.notStrictEqual(
    alerts.renderSignature(tomorrow, at(2026, 12, 5, 23)),
    alerts.renderSignature(tomorrow, at(2026, 12, 6, 0, 30)),
    '"until 6 AM Sun" becomes "until 6 AM" after midnight'
  );
});
