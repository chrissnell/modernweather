// The wording of weather alerts, from the old page's weather-alerts.js, in the station's time
// zone rather than the reader's.

export const MAX_SHOWN = 3;

const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTHS = [
  'January', 'February', 'March', 'April', 'May', 'June',
  'July', 'August', 'September', 'October', 'November', 'December'
];

export const SECTIONS = [
  ['what', 'What'],
  ['where', 'Where'],
  ['when', 'When'],
  ['impacts', 'Impacts'],
  ['actions', 'What to do']
] as const;

export interface AlertTimes {
  beginsAt?: number;
  expiresAt?: number;
  issuedAt?: number;
  office?: string;
}

interface Parts {
  y: number;
  mo: number;
  d: number;
  h: number;
  mi: number;
  wd: number;
}

const partsFmt = new Map<string, Intl.DateTimeFormat>();

function parts(ms: number, tz?: string): Parts {
  const key = tz ?? '';
  let f = partsFmt.get(key);
  if (!f) {
    const options: Intl.DateTimeFormatOptions = {
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: 'numeric',
      minute: 'numeric',
      weekday: 'short',
      hourCycle: 'h23'
    };
    // A zone this browser does not know falls back to the reader's, as in time.ts.
    try {
      f = new Intl.DateTimeFormat('en-US', { ...options, timeZone: tz });
    } catch {
      f = new Intl.DateTimeFormat('en-US', options);
    }
    partsFmt.set(key, f);
  }
  const p = Object.fromEntries(f.formatToParts(ms).map((x) => [x.type, x.value]));
  return {
    y: Number(p.year),
    mo: Number(p.month) - 1,
    d: Number(p.day),
    h: Number(p.hour) % 24,
    mi: Number(p.minute),
    wd: ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'].indexOf(p.weekday ?? '')
  };
}

/** Whole calendar days from a to b, at the station. */
function daysApart(a: number, b: number, tz?: string): number {
  const pa = parts(a, tz);
  const pb = parts(b, tz);
  return Math.round((Date.UTC(pb.y, pb.mo, pb.d) - Date.UTC(pa.y, pa.mo, pa.d)) / 86_400_000);
}

/** "6 AM", "6:30 PM"; with `words`, "noon" and "midnight". */
function clock(ms: number, words: boolean, tz?: string): string {
  const { h, mi } = parts(ms, tz);
  if (words && mi === 0 && h === 12) return 'noon';
  if (words && mi === 0 && h === 0) return 'midnight';
  const h12 = h % 12 === 0 ? 12 : h % 12;
  const suffix = h < 12 ? 'AM' : 'PM';
  return mi === 0 ? `${h12} ${suffix}` : `${h12}:${String(mi).padStart(2, '0')} ${suffix}`;
}

/** "8:00 AM": the issued time always shows its minutes. */
function clockFull(ms: number, tz?: string): string {
  const { h, mi } = parts(ms, tz);
  const h12 = h % 12 === 0 ? 12 : h % 12;
  return `${h12}:${String(mi).padStart(2, '0')} ${h < 12 ? 'AM' : 'PM'}`;
}

/** Nothing for today, the short weekday within six days, otherwise "Dec 14". */
function shortDay(ms: number, now: number, tz?: string): string {
  const gap = daysApart(now, ms, tz);
  const p = parts(ms, tz);
  if (gap === 0) return '';
  if (gap > 0 && gap < 7) return DAYS[p.wd]!.slice(0, 3);
  return `${MONTHS[p.mo]!.slice(0, 3)} ${p.d}`;
}

function longDate(ms: number, tz?: string): string {
  const p = parts(ms, tz);
  return `${DAYS[p.wd]}, ${MONTHS[p.mo]} ${p.d}`;
}

function upcoming(a: AlertTimes, now: number): boolean {
  return a.beginsAt !== undefined && a.beginsAt > now;
}

/** The banner's time: "until 6 AM Sat", "from Sun noon", "until further notice". */
export function shortTime(a: AlertTimes, now: number, tz?: string): string {
  if (upcoming(a, now)) {
    const day = shortDay(a.beginsAt!, now, tz);
    return `from ${day ? day + ' ' : ''}${clock(a.beginsAt!, true, tz)}`;
  }
  if (a.expiresAt === undefined) return 'until further notice';
  const day = shortDay(a.expiresAt, now, tz);
  return `until ${clock(a.expiresAt, true, tz)}${day ? ' ' + day : ''}`;
}

/** The details' time line. */
export function timingLine(a: AlertTimes, now: number, tz?: string): string {
  if (upcoming(a, now)) {
    const until =
      a.expiresAt !== undefined
        ? `until ${clock(a.expiresAt, false, tz)} ${DAYS[parts(a.expiresAt, tz).wd]}`
        : 'until further notice';
    return `Starts ${clock(a.beginsAt!, false, tz)} ${longDate(a.beginsAt!, tz)}, ${until}`;
  }
  if (a.expiresAt === undefined) return 'In effect now, until further notice';
  return `In effect now, until ${clock(a.expiresAt, false, tz)} ${longDate(a.expiresAt, tz)}`;
}

/** "National Weather Service Boulder CO" → "Boulder". */
export function officeTown(office: string | undefined): string | undefined {
  if (!office) return undefined;
  const town = office
    .replace(/^National Weather Service\s+/, '')
    .replace(/\s+[A-Z]{2}$/, '')
    .trim();
  return town || undefined;
}

/** "From the National Weather Service, Boulder · issued 8:00 AM today". */
export function sourceLine(a: AlertTimes, now: number, tz?: string): string {
  const town = officeTown(a.office);
  let line = town ? `From the National Weather Service, ${town}` : 'From the National Weather Service';
  if (a.issuedAt !== undefined) {
    const gap = daysApart(a.issuedAt, now, tz);
    const day = gap === 0 ? 'today' : gap === 1 ? 'yesterday' : longDate(a.issuedAt, tz);
    line += ` · issued ${clockFull(a.issuedAt, tz)} ${day}`;
  }
  return line;
}

/** Warnings and watches get the triangle; advisories and statements the circled i. */
export function levelIcon(level: string): 'triangle' | 'info' {
  return level === 'warning' || level === 'watch' ? 'triangle' : 'info';
}
