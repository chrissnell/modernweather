// Times on the page are the station's, not the reader's: a forecast day is the station's day.

const cache = new Map<string, Intl.DateTimeFormat>();

function fmt(tz: string | undefined, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${tz ?? ''}|${JSON.stringify(options)}`;
  let f = cache.get(key);
  if (!f) {
    try {
      f = new Intl.DateTimeFormat('en-US', { ...options, timeZone: tz });
    } catch {
      f = new Intl.DateTimeFormat('en-US', options);
    }
    cache.set(key, f);
  }
  return f;
}

/** "7:12 AM". */
export function clock(ms: number | undefined, tz?: string): string {
  return ms === undefined ? '–' : fmt(tz, { hour: 'numeric', minute: '2-digit' }).format(ms);
}

/** "3 PM". */
export function hour(ms: number, tz?: string): string {
  return fmt(tz, { hour: 'numeric' }).format(ms);
}

/** The hour of day, 0–23, at the station. */
export function hourOfDay(ms: number, tz?: string): number {
  return Number(fmt(tz, { hour: 'numeric', hourCycle: 'h23' }).format(ms));
}

/** "Dec 21". */
export function shortDate(ms: number, tz?: string): string {
  return fmt(tz, { month: 'short', day: 'numeric' }).format(ms);
}

/** "Wednesday". */
export function weekday(ms: number, tz?: string): string {
  return fmt(tz, { weekday: 'long' }).format(ms);
}

/** "Wed". */
export function shortWeekday(ms: number, tz?: string): string {
  return fmt(tz, { weekday: 'short' }).format(ms);
}

/** "Mon Dec 21, 5:00 PM", for alerts and records. */
export function dateTime(ms: number | undefined, tz?: string): string {
  if (ms === undefined) return '–';
  return fmt(tz, { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }).format(ms);
}

/** "Dec 21, 2025", for almanac records. */
export function longDate(ms: number | undefined, tz?: string): string {
  if (ms === undefined) return '–';
  return fmt(tz, { month: 'short', day: 'numeric', year: 'numeric' }).format(ms);
}

/** "4s", "3m", "2h", "5d": how long ago, for the live indicator. */
export function age(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h} h`;
  return `${Math.floor(h / 24)} days`;
}
