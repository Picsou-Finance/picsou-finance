import base from './playwright.build.config'

// `make readme-screenshots`: retakes the images of the four READMEs from the demo, whose figures are
// all fictional. Not a test suite, so `make test-e2e` and CI leave it out.
const server = base.webServer as { env: Record<string, string> }

export default {
  ...base,
  testDir: './screenshots',
  timeout: 120_000,
  // An image is worth waiting for: a busy machine takes longer than a test should.
  expect: { timeout: 45_000 },
  webServer: { ...server, env: { ...server.env, VITE_DEMO_MODE: 'true' } },
}
