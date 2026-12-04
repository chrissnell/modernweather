import { field, type FieldCopy } from './types';

export const auth = {
  setup: {
    title: 'Welcome to RemoteWeather',
    blurb: 'Create the administrator account to get started.',
    create: 'Create my account',
    creating: 'Creating…',
    claimed: {
      heading: 'Already set up',
      body: 'This machine already has an administrator account.'
    }
  },
  signIn: {
    title: 'Sign in',
    submit: 'Sign in',
    submitting: 'Signing in…',
    /* One message for both wrong-username and wrong-password: naming which was wrong tells
       anyone who asks which usernames exist. */
    failed: "That username and password don't match.",
    rateLimited: 'Too many attempts. Wait a moment and try again.',
    signedOut: 'You have been signed out.',
    sessionExpired: 'Your session expired. Sign in again to carry on.'
  },
  firstRun: {
    heading: 'Getting started',
    collapsed: 'Getting started — all done',
    dismiss: 'Hide this',
    steps: {
      account: 'Create your administrator account',
      station: 'Connect a weather station',
      readings: 'Check that readings are arriving',
      storage: 'Choose where to keep your readings',
      website: 'Put your weather on the web',
      share: 'Share your data with weather services'
    },
    optional: 'optional',
    done: 'done',
    youAreHere: 'you are here',
    doneWhen:
      'The first three are what matter. The rest stay here until you do them, and nothing nags.'
  },
  fields: {
    setupCode: field({
      label: 'Setup code',
      hint: 'Printed to the console when RemoteWeather started.',
      more: "Dashes, spaces and lower case are fine. It works once. Can't find it? Run modernweather reset-setup-token on this machine to print a new one."
    }),
    username: field({
      label: 'Username',
      hint: 'What you will sign in with.'
    }),
    password: field({
      label: 'Password',
      hint: 'At least 12 characters. A phrase is easier to type than a jumble.'
    }),
    passwordAgain: field({
      label: 'Password again',
      hint: 'Type it again to catch typos.'
    }),
    // Sign-in shows no hints: the account already exists.
    signInUsername: field({ label: 'Username', hint: '' }),
    signInPassword: field({ label: 'Password', hint: '' })
  } satisfies Record<string, FieldCopy>
};
