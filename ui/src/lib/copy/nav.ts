import type { PageCopy } from './types';

/**
 * The sidebar, in the order an admin sets things up: stations, then where readings are
 * kept, then the website and the services readings are shared with. `section` is the
 * server's `display.section`, which is how each item shows its current state.
 */
export interface NavItem {
  readonly href: string;
  readonly label: string;
  readonly section: string;
}

export const nav: readonly NavItem[] = [
  { href: '/', label: 'Overview', section: 'home' },
  { href: '/stations', label: 'Stations', section: 'stations' },
  { href: '/data-storage', label: 'Storage', section: 'storage' },
  { href: '/website', label: 'Website', section: 'website' },
  { href: '/share', label: 'Sharing', section: 'share' }
];

export const systemNav: readonly NavItem[] = [
  { href: '/system/activity', label: 'Activity log', section: 'system' },
  { href: '/system/traffic', label: 'Traffic', section: 'system' },
  { href: '/system/diagnostics', label: 'Diagnostics', section: 'system' },
  { href: '/system/machine', label: 'This machine', section: 'system' },
  { href: '/system/administrator', label: 'Administrator', section: 'system' },
  { href: '/system/advanced', label: 'Advanced', section: 'system' }
];

export const appName = 'ModernWeather';

export const common = {
  save: 'Save',
  saving: 'Saving…',
  cancel: 'Cancel',
  close: 'Close',
  back: 'Back',
  retry: 'Retry',
  details: 'Details',
  more: 'More',
  less: 'Less',
  delete: 'Delete',
  remove: 'Remove',
  add: 'Add',
  copy: 'Copy',
  copied: 'Copied',
  download: 'Download',
  test: 'Test connection',
  testing: 'Testing…',
  runNow: 'Run now',
  restart: 'Restart',
  signIn: 'Sign in',
  signOut: 'Sign out',
  skipForNow: 'Skip for now',
  loading: 'Loading…',
  never: 'Never',
  unknown: 'Unknown',
  none: 'None',
  yes: 'Yes',
  no: 'No',
  on: 'On',
  off: 'Off',
  live: 'live',
  reconnecting: 'reconnecting',
  disconnected: 'disconnected',
  offline: "Can't reach ModernWeather.",
  offlineHint:
    'The page is showing what it last knew. It will catch up on its own when the connection comes back.',
  lastUpdated: (when: string) => `last updated ${when}`,
  notSetUp: 'Not set up',
  themeLight: 'Light',
  themeDark: 'Dark',
  // Not "device": §0.2 bans the word because the current UI alternates it with "station"
  // within one screen, and the lint is what stops that recurring. Here it would have meant
  // the operator's laptop rather than their weather station -- a real collision, and the
  // answer is a different word rather than an exception, because an exception outside
  // `advanced.ts` is the hole the rule has no way to close.
  followSystem: 'Match my system'
} as const;

export const pages: Record<string, PageCopy> = {
  home: {
    title: 'Overview'
  }
};
