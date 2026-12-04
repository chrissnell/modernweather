import { field, type FieldCopy } from './types';

export const storage = {
  index: {
    title: 'Storage',
    blurb: 'Where your readings are kept, and who else gets them.',
    database: 'Weather database',
    databaseSummary: 'Keeps your history. Every install needs one.',
    databaseMissing: 'Not set up',
    send: 'Send to another RemoteWeather',
    sendSummary: 'Copy every reading to another RemoteWeather.',
    receive: 'Receive from another RemoteWeather',
    receiveSummary: 'Accept readings from other RemoteWeather installs.',
    open: 'Configure',
    setUp: 'Set up'
  },
  database: {
    title: 'Weather database',
    blurb: 'PostgreSQL with TimescaleDB. Your readings and history are kept here.',
    sections: { connection: 'Connection', state: 'Status' },
    summaryHistoryNote: 'Hourly and daily summaries are built here so long charts draw quickly.',
    needsZone: {
      heading: 'Set a time zone on each station first',
      body: 'Daily totals start at each station’s midnight. Missing a time zone:'
    },
    noDatabase: {
      heading: 'No weather database yet',
      body: 'Live readings work without one, but history needs it. Enter the connection below.'
    },
    unreachable: {
      heading: "Can't reach the weather database",
      body: 'Readings are held and written when it comes back. Your website and phone app keep working.',
      held: (n: number) => `${n} readings waiting to be written.`
    },
    nothingWriting: 'Nothing is writing readings yet.',
    setup: {
      summary: 'Setting up a database for the first time?',
      body: 'Install PostgreSQL and TimescaleDB, then run this in psql as the postgres user:',
      sql: "CREATE USER remoteweather WITH PASSWORD 'choose-a-password';\nCREATE DATABASE weather OWNER remoteweather;\n\\c weather\nCREATE EXTENSION IF NOT EXISTS timescaledb;",
      after: 'Then enter localhost, weather, remoteweather and that password below.'
    },
    credentialsNeeded:
      'Enter the user and password. The stored ones are never shown, so each save needs them.',
    missingHostOrName: 'Enter a host and a database name.',
    storedUser: 'Stored, not shown.',
    sslModes: [
      { value: 'require', label: 'require: encrypt the connection' },
      { value: 'prefer', label: 'prefer: encrypt if the server offers it' },
      { value: 'disable', label: 'disable: no encryption (same machine only)' },
      {
        value: 'verify-full',
        label: 'verify-full: encrypt and check the certificate'
      }
    ]
  },
  send: {
    title: 'Send to another RemoteWeather',
    blurb: 'Every reading is also sent to another RemoteWeather, which keeps its own copy.',
    sections: { state: 'Status' },
    notSending: {
      heading: 'Not sending to anyone',
      body: 'No other RemoteWeather is set up to receive your readings.'
    },
    nothingToReport: 'This machine holds no unsent readings and has no peers.',
    unsent: 'Unsent readings',
    unsentWaiting: (n: number, size: string) => `${n} readings waiting to be sent (${size}).`,
    unsentBytes: (size: string) => `${size} waiting to be sent.`,
    unsentNone: 'Nothing is waiting. Every reading has been delivered.',
    lastDelivery: 'Last delivery',
    timeRemaining: (human: string) => `Room for about ${human} more at the current rate.`,
    timeRemainingUnknown: 'Not enough recent traffic to say how long the room will last.',
    ceilingAdvisory: (ceiling: string, lag: string, needed: string) =>
      `Unsent readings may use ${ceiling} and are dropped after ${lag}. At the current rate that needs ${needed}, so a long outage loses the oldest readings first.`,
    ceilingAdvisoryOk: (ceiling: string, lag: string) =>
      `${ceiling} of room covers the full ${lag}.`,
    peerReported: 'Reported by the peer',
    peerReportedDepth: (n: number) => `${n} readings`,
    peerReportedNote:
      'These figures come from the peers. The figure above is what this machine holds.',
    peerReportedNone: 'Not reported'
  },
  receive: {
    title: 'Receive from another RemoteWeather',
    blurb: 'Readings from other installs appear under Stations.',
    sections: { listener: 'Status', peers: 'Peers', enrolment: 'Enrolment' },
    notAccepting: 'Not accepting readings from other installs.',
    peerColumns: {
      name: 'Peer',
      stations: 'Stations',
      lastSeen: 'Last seen',
      depth: 'Unsent (reported)'
    },
    noPeers: {
      heading: 'No peers yet',
      body: 'Nothing is sending readings to this machine.'
    },
    notCollector: 'This machine doesn’t accept new peers.',
    open: 'Open',
    closed: 'Closed',
    enrolmentOpen: (n: number) =>
      n === 1
        ? 'One enrolment code is outstanding. Anyone holding it can enrol a new peer.'
        : `${n} enrolment codes are outstanding. Anyone holding one can enrol a new peer.`,
    enrolmentNone: 'No enrolment codes are outstanding.',
    enrolmentColumns: { peer: 'Peer', issued: 'Issued', expires: 'Expires' },
    enrolmentLog: 'Enrolment history',
    enrolmentLogColumns: { when: 'When', peer: 'Peer', outcome: 'Outcome' },
    enrolmentLogEmpty: 'Nothing has enrolled yet.',
    outcomes: {
      used: 'Enrolled',
      expired: 'Expired unused',
      open: 'Still open'
    },
    unavailable: 'Issuing and revoking codes from here isn’t available yet.'
  },
  fields: {
    host: field({
      label: 'Host',
      hint: 'Hostname or IP address. Use localhost if it runs on this machine.'
    }),
    port: field({ label: 'Port', hint: 'Usually 5432.' }),
    database: field({
      label: 'Database',
      hint: 'The database name, for example weather.'
    }),
    user: field({
      label: 'User',
      hint: 'The database user RemoteWeather connects as.'
    }),
    password: field({ label: 'Password', hint: "That user's password." }),
    sslMode: field({
      label: 'SSL mode',
      hint: 'Use require, or disable if the database is on this machine.',
      more: "'require' encrypts the connection. 'disable' is fine when the database runs on this same machine. 'verify-full' also checks the database's certificate, which needs a certificate authority both ends trust."
    }),
    timezone: field({
      label: 'Time zone',
      hint: 'The time zone the database reports timestamps in. UTC is the safe answer.'
    }),
    url: field({
      label: 'Connection',
      hint: 'The whole connection string, if you would rather paste one.'
    }),
    peerAddress: field({
      label: 'Peer address',
      hint: 'host:port of the other RemoteWeather that should receive your readings.'
    }),
    peerTls: field({
      label: 'Encrypt the link',
      hint: 'Leave on unless the peer is on the same machine.'
    }),
    listenPort: field({
      label: 'Listening port',
      hint: 'Other installs connect here. The phone app uses it too.'
    }),
    spoolCeiling: field({
      label: 'Room for unsent readings',
      hint: 'Disk space unsent readings may use before the oldest are dropped.'
    }),
    spoolMaxLag: field({
      label: 'Drop after',
      hint: 'How long readings wait for a peer before they are dropped.'
    })
  } satisfies Record<string, FieldCopy>
};
