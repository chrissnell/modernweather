// Ported from the old page's weather-alerts.test.js, in a fixed station time zone.
import { describe, expect, it } from 'vitest';
import { levelIcon, officeTown, shortTime, sourceLine, timingLine } from './alerts';

const TZ = 'America/Denver';
// 5 December 2026 is a Saturday; Denver is UTC−7 in December.
const at = (y: number, mo: number, d: number, h: number, mi = 0) => Date.UTC(y, mo - 1, d, h + 7, mi);
const NOW = at(2026, 12, 5, 9);

describe('alert wording', () => {
  it('reads "until" for an alert in effect', () => {
    expect(shortTime({ beginsAt: at(2026, 12, 5, 6), expiresAt: at(2026, 12, 5, 18) }, NOW, TZ)).toBe('until 6 PM');
    expect(shortTime({ expiresAt: at(2026, 12, 5, 18, 30) }, NOW, TZ)).toBe('until 6:30 PM');
  });

  it('names the next day across midnight', () => {
    expect(shortTime({ expiresAt: at(2026, 12, 6, 1) }, at(2026, 12, 5, 23), TZ)).toBe('until 1 AM Sun');
    expect(shortTime({ expiresAt: at(2026, 12, 6, 0) }, NOW, TZ)).toBe('until midnight Sun');
  });

  it('names the date a week or more away', () => {
    expect(shortTime({ expiresAt: at(2026, 12, 14, 6) }, NOW, TZ)).toBe('until 6 AM Dec 14');
  });

  it('reads "from" before an alert begins', () => {
    expect(shortTime({ beginsAt: at(2026, 12, 6, 12), expiresAt: at(2026, 12, 7, 18) }, NOW, TZ)).toBe('from Sun noon');
    expect(shortTime({ beginsAt: at(2026, 12, 5, 21) }, NOW, TZ)).toBe('from 9 PM');
  });

  it('reads "until further notice" with no end', () => {
    expect(shortTime({}, NOW, TZ)).toBe('until further notice');
  });

  it('words the details’ timing line', () => {
    expect(timingLine({ beginsAt: at(2026, 12, 5, 6), expiresAt: at(2026, 12, 6, 6) }, NOW, TZ)).toBe(
      'In effect now, until 6 AM Sunday, December 6'
    );
    expect(timingLine({ beginsAt: at(2026, 12, 7, 12), expiresAt: at(2026, 12, 8, 18) }, NOW, TZ)).toBe(
      'Starts 12 PM Monday, December 7, until 6 PM Tuesday'
    );
    expect(timingLine({}, NOW, TZ)).toBe('In effect now, until further notice');
  });

  it('drops the agency and the state from the office', () => {
    expect(officeTown('National Weather Service Boulder CO')).toBe('Boulder');
    expect(officeTown('National Weather Service Grand Junction CO')).toBe('Grand Junction');
    expect(officeTown(undefined)).toBeUndefined();
  });

  it('writes the source line', () => {
    const office = 'National Weather Service Boulder CO';
    expect(sourceLine({ office, issuedAt: at(2026, 12, 5, 8) }, NOW, TZ)).toBe(
      'From the National Weather Service, Boulder · issued 8:00 AM today'
    );
    expect(sourceLine({ office, issuedAt: at(2026, 12, 4, 21, 15) }, NOW, TZ)).toBe(
      'From the National Weather Service, Boulder · issued 9:15 PM yesterday'
    );
    expect(sourceLine({ office, issuedAt: at(2026, 12, 3, 8) }, NOW, TZ)).toBe(
      'From the National Weather Service, Boulder · issued 8:00 AM Thursday, December 3'
    );
    expect(sourceLine({}, NOW, TZ)).toBe('From the National Weather Service');
  });

  it('gives warnings and watches the triangle', () => {
    expect(levelIcon('warning')).toBe('triangle');
    expect(levelIcon('watch')).toBe('triangle');
    expect(levelIcon('advisory')).toBe('info');
    expect(levelIcon('statement')).toBe('info');
  });

  it('falls back to the reader\'s zone when the station\'s is unknown here', () => {
    expect(() => shortTime({ expiresAt: at(2026, 12, 5, 18) }, NOW, 'Mars/Olympus')).not.toThrow();
    expect(() => sourceLine({ issuedAt: NOW }, NOW, '')).not.toThrow();
  });
});
