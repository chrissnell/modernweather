import { field, type FieldCopy } from './types';

export const system = {
  index: {
    title: 'System',
    sections: [
      { href: '/system/activity', label: 'Activity', summary: 'What has been happening.' },
      {
        href: '/system/traffic',
        label: 'Traffic',
        summary: 'Who is using your website and data, as it happens.'
      },
      { href: '/system/diagnostics', label: 'Diagnostics', summary: 'Everything running now.' },
      { href: '/system/machine', label: 'This machine', summary: 'Version, uptime, serial ports.' },
      {
        href: '/system/administrator',
        label: 'Administrator',
        summary: 'Your password and where you are signed in.'
      },
      {
        href: '/system/advanced',
        label: 'Advanced',
        summary: 'Addresses and ports, raw settings, metrics.'
      }
    ]
  },
  activity: {
    title: 'Activity',
    columns: { ts: 'Time', level: 'Level', target: 'Where', message: 'What happened' },
    filters: {
      level: 'Show',
      stream: 'Log',
      station: 'Station',
      search: 'Search'
    },
    streams: { app: 'System', access: 'Web requests', both: 'All logs' },
    levels: {
      error: 'Errors only',
      warn: 'Warnings and errors',
      info: 'Normal',
      debug: 'Detailed',
      trace: 'Everything'
    },
    pause: 'Pause',
    resume: 'Resume',
    autoscroll: 'Follow',
    download: 'Download',
    empty: { heading: 'Nothing logged yet', body: 'Entries appear here as they happen.' },
    caughtUp: 'live',
    gap: (n: number) => `${n} entries skipped: they arrived faster than they could be shown`,
    gapRepeated: 'Entries are arriving faster than this page can show. Narrow the filters.',
    bufferCap: (n: number) => `Showing the newest ${n} entries.`,
    fullLog: 'Open the full log',
    moreDetail: {
      heading: 'Show more detail',
      forLabel: 'For',
      detailLabel: 'Detail',
      durationLabel: 'For how long',
      turnOn: 'Turn on',
      durations: {
        '5m': '5 minutes',
        '10m': '10 minutes',
        '30m': '30 minutes',
        '1h': '1 hour',
        forever: 'Until I turn it off'
      },
      standing: (subject: string) => `Recording extra detail (${subject}).`,
      stop: 'Stop',
      captureNote: 'This changes what is recorded, not only what is shown. More detail fills the log faster.'
    }
  },
  traffic: {
    title: 'Traffic',
    blurb:
      'Visits to your website and requests for your weather data, newest at the bottom. Names appear a moment after the address when they can be found.',
    columns: {
      ts: 'Time',
      from: 'From',
      ip: 'Address',
      host: 'Name',
      kind: 'Type',
      client: 'Client',
      agent: 'Client as sent',
      site: 'Site',
      via: 'Came through',
      method: 'Method',
      path: 'Asked for',
      status: 'HTTP code',
      result: 'Result',
      took: 'Took'
    },
    columnsMenu: 'Columns',
    wrap: 'Wrap long text',
    resetColumns: 'Reset columns',
    resizeColumn: (name: string) => `Resize ${name}. Double-click or press Enter to fit it to its longest entry.`,
    pixels: (n: number) => `${n} pixels`,
    kinds: { web: 'Website', rest: 'Data (REST)', grpc: 'Data (gRPC)' },
    clients: { browser: 'Browsers', app: 'App', bot: 'Bots', other: 'Other' },
    build: (build: string) => `(build ${build})`,
    noClient: 'Not given',
    search: 'Search addresses, names, clients and paths',
    pause: 'Pause',
    resume: 'Resume',
    autoscroll: 'Follow',
    open: 'open',
    ok: 'OK',
    /** gRPC's own result codes, in words. Anything else reads as "Error (code n)". */
    grpcResults: {
      1: 'Cancelled',
      3: 'Bad request',
      4: 'Timed out',
      5: 'Not found',
      7: 'Not allowed',
      8: 'Too busy',
      12: 'Not supported',
      13: 'Server error',
      14: 'Unavailable',
      16: 'Not signed in'
    } as Record<number, string>,
    grpcError: (code: number) => `Error (code ${code})`,
    took: {
      ms: (n: number) => `${n} ms`,
      s: (n: number) => `${n.toFixed(1)} s`,
      min: (n: number) => `${n} min`
    },
    via: (proxy: string) => `Came through ${proxy}`,
    empty: 'No one has visited since the app started.',
    emptyFiltered: 'Nothing matches these filters.',
    cap: (n: number) => `Showing the newest ${n} requests.`
  },
  diagnostics: {
    title: 'Diagnostics',
    blurb: 'Everything running now, grouped by section.',
    columns: { what: 'What', status: 'Status', schedule: 'Schedule', lastRun: 'Last run' },
    runNow: 'Run now',
    restart: 'Restart',
    restartTitle: 'Restart this?',
    restartBody: 'It stops and starts again with the saved settings.',
    noStopNote: 'To turn something off, change it on its own page.'
  },
  machine: {
    title: 'This machine',
    rows: {
      version: 'Version',
      target: 'Built for',
      hostname: 'Host name',
      os: 'Operating system',
      started: 'Started',
      uptime: 'Running for',
      pid: 'Process ID',
      serialPorts: 'Serial ports',
      listening: 'Listening on'
    },
    noSerialPorts: 'None found.'
  },
  administrator: {
    title: 'Administrator',
    signedInAs: 'Signed in as',
    changePassword: 'Change password',
    passwordChanged: 'Password changed. Every other browser has been signed out.',
    sessionsHeading: 'Where you are signed in',
    sessionColumns: { created: 'Signed in', lastSeen: 'Last used', from: 'From', agent: 'Browser' },
    thisSession: 'This browser',
    revoke: 'Sign out',
    signOutEverywhere: 'Sign out everywhere',
    signOutEverywhereTitle: 'Sign out of every browser?',
    signOutEverywhereBody: 'Every browser, including this one, will have to sign in again.',
    recoveryNote: 'Locked out? Run this on the machine:',
    recoveryCommand: 'modernweather reset-password'
  },
  advanced: {
    title: 'Advanced',
    sections: {
      admin: 'Addresses and ports',
      raw: 'Raw settings',
      metrics: 'Metrics'
    },
    boundElsewhere: (bound: string, configured: string) =>
      `This page is listening on ${bound}, not the saved ${configured}.`,
    portChangeWarning: (url: string) =>
      `After saving, this page moves to ${url}. Your browser won't follow on its own.`,
    portChangeConfirm: 'Change the address',
    rawNote: 'All settings as a JSON file. Passwords and keys are left out.',
    metricsNote: 'For Prometheus or another monitoring system.',
    openMetrics: 'Open the metrics page'
  },
  fields: {
    currentPassword: field({
      label: 'Current password',
      hint: 'The password you sign in with now.'
    }),
    newPassword: field({
      label: 'New password',
      hint: 'At least 12 characters. A phrase is easier to type than a jumble.',
      more: 'Length is what matters. Very common passwords are refused whatever their length.'
    }),
    newPasswordAgain: field({
      label: 'New password again',
      hint: 'Type it again to catch typos.'
    }),
    sessionLifetime: field({
      label: 'Stay signed in for',
      hint: 'How long a browser stays signed in without being used.'
    }),
    managementListenAddr: field({
      label: 'Admin address',
      hint: '127.0.0.1 means this machine only. 0.0.0.0 means every network.'
    }),
    managementPort: field({
      label: 'Admin port',
      hint: 'The port this admin page is served on.'
    }),
    managementTlsCert: field({
      label: 'Admin certificate file',
      hint: 'Full path to a PEM certificate, to serve this page over https.'
    }),
    managementTlsKey: field({
      label: 'Admin private key file',
      hint: 'Full path to the matching PEM private key.'
    }),
    httpPort: field({ label: 'Website port', hint: 'The port your public website is served on.' }),
    httpsPort: field({
      label: 'Website https port',
      hint: 'The port your public website is served on over https.'
    }),
    listenAddr: field({
      label: 'Website address',
      hint: 'The address your public website listens on. 0.0.0.0 means every network.'
    }),
    grpcPort: field({
      // Node-to-node only (peer ingest and enrolment); the phone app uses the website port.
      label: 'Peer port',
      hint: 'The port other ModernWeather installs send readings to.',
      more: 'Only used between ModernWeather installs. The phone app uses the website port. Change it only if something else here already uses 50051, and then change it on every install that sends here.'
    })
  } satisfies Record<string, FieldCopy>
};
