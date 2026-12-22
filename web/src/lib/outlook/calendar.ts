// Gregorian calendar arithmetic in the station's IANA time zone.

const formatters = new Map<string, Intl.DateTimeFormat>();

function formatter(timeZone: string): Intl.DateTimeFormat {
  let f = formatters.get(timeZone);
  if (!f) {
    f = new Intl.DateTimeFormat('en-US', {
      timeZone,
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: 'numeric',
      hourCycle: 'h23'
    });
    formatters.set(timeZone, f);
  }
  return f;
}

function parts(date: Date, timeZone: string): { day: number; hour: number } {
  const p: Record<string, number> = {};
  for (const { type, value } of formatter(timeZone).formatToParts(date)) p[type] = Number(value);
  const day = Date.UTC(p.year ?? 1970, (p.month ?? 1) - 1, p.day ?? 1) / 86_400_000;
  return { day, hour: (p.hour ?? 0) % 24 };
}

/** The local calendar day as a count of days since 1970-01-01; differences are calendar days. */
export function localDay(date: Date, timeZone: string): number {
  return parts(date, timeZone).day;
}

/** The local hour, 0–23. */
export function localHour(date: Date, timeZone: string): number {
  return parts(date, timeZone).hour;
}

/** 1 = Sunday, as Foundation's `Calendar.weekday`. */
export function weekdayOfDay(day: number): number {
  return new Date(day * 86_400_000).getUTCDay() + 1;
}

export function localWeekday(date: Date, timeZone: string): number {
  return weekdayOfDay(localDay(date, timeZone));
}
