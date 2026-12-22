// Time and day words relative to now, in the station's time zone.

import { localDay, localHour, weekdayOfDay } from './calendar';
import type { ClockHour, DayWord, TimeWord } from './types';

/** Local hours where each part of the day starts; night runs until `MORNING`. */
const MORNING = 5;
const AFTERNOON = 12;
const EVENING = 17;
const NIGHT = 21;

/**
 * A night belongs to the evening it starts on; its hours after midnight are
 * "overnight" while that night is the current one.
 */
export function timeWord(date: Date, now: Date, timeZone: string): TimeWord {
  const hour = localHour(date, timeZone);
  const nowHour = localHour(now, timeZone);
  const day = localDay(date, timeZone);
  const days = day - localDay(now, timeZone);

  if (hour >= MORNING && hour < NIGHT) {
    if (days <= 0) return hour < AFTERNOON ? 'thisMorning' : hour < EVENING ? 'thisAfternoon' : 'thisEvening';
    if (days === 1) return 'tomorrow';
    return { weekday: weekdayOfDay(day), night: false };
  }
  // Which night, counted from the one that starts this evening.
  const night = hour < MORNING ? days - 1 : days;
  if (night <= -1) return 'overnight'; // the night we are in, after midnight
  if (night === 0) return hour < MORNING && nowHour >= MORNING ? 'overnight' : 'tonight';
  if (night === 1) return 'tomorrowNight';
  return { weekday: weekdayOfDay(hour < MORNING ? day - 1 : day), night: true };
}

export function dayWord(date: Date, now: Date, timeZone: string): DayWord {
  const day = localDay(date, timeZone);
  const days = day - localDay(now, timeZone);
  if (days === 0) return 'today';
  if (days === 1) return 'tomorrow';
  return { weekday: weekdayOfDay(day), nextWeek: days >= 7 };
}

export function clockHour(date: Date, timeZone: string): ClockHour {
  return localHour(date, timeZone);
}

export function sameTimeWord(a: TimeWord, b: TimeWord): boolean {
  if (typeof a === 'string' || typeof b === 'string') return a === b;
  return a.weekday === b.weekday && a.night === b.night;
}

export function sameDayWord(a: DayWord, b: DayWord): boolean {
  if (typeof a === 'string' || typeof b === 'string') return a === b;
  return a.weekday === b.weekday && a.nextWeek === b.nextWeek;
}

const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];

export function weekdayName(weekday: number): string {
  return WEEKDAYS[(((weekday - 1) % 7) + 7) % 7] ?? '';
}
