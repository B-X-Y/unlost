// Load before app.js in a temporary copy of the desktop page. Only Tauri
// commands are simulated. The controls, events and rendered verdicts are real.
(() => {
  localStorage.removeItem('unlost.settings.v1');
  let verify;
  let fingerprint;
  window.__TAURI__ = {
    event: { listen() {} },
    core: {
      async invoke(name, args) {
        switch (name) {
          case 'defaults': return { ignore: [] };
          case 'path_kind': return 'folder';
          case 'run_verify': return verify(args);
          case 'pick_save_path': return fingerprint.output || 'photos.json';
          case 'save_manifest': return fingerprint;
          default: throw new Error('Unexpected command ' + name);
        }
      },
    },
  };

  function check(condition, message) {
    if (!condition) throw new Error(message);
  }

  async function run() {
    await setSource('folder', 'memory card');
    addBackup('archive');
    const results = document.querySelector('#results');
    const clear = () => results.hidden && !results.childElementCount;
    const match = ({ source, options, destinations }) => ({
      source, options, sourceFiles: 1, sourceBytes: 4, sourceIssues: [],
      startedAt: 0, finishedAt: 1,
      destinations: destinations.map((path) => ({
        path, issues: [], files: [{ path: 'sample.mov', status: 'match' }],
        summary: { matched: 1, missing: 0, unreadable: 0, sizeMismatch: 0, corrupted: 0, scanIssues: 0 },
      })),
    });
    async function pass() {
      verify = match;
      await runVerify();
      check(!results.hidden && results.querySelector('.verdict.ok'), 'Missing successful verdict');
    }

    await pass();
    document.querySelector('#fp-algorithm').value = 'sha256';
    document.querySelector('#fp-algorithm').dispatchEvent(new Event('change'));
    check(!results.hidden, 'Fingerprint settings cleared an unrelated check');
    await setSource('folder', 'another card');
    check(clear(), 'Changing cards left the old results visible');
    await pass();
    await setSource('folder', 'another card');
    check(clear(), 'Reselecting the same drive retained the old verdict');
    await pass();
    addBackup('offsite');
    check(clear(), 'Adding a backup retained the old verdict');
    await pass();
    document.querySelector('#backup-list [title="Remove"]').click();
    check(clear(), 'Removing a backup retained the old verdict');
    await pass();
    document.querySelector('input[value="quick"]').click();
    check(clear(), 'Changing method retained the old verdict');

    for (const error of ['cancelled', 'Drive unavailable']) {
      await pass();
      verify = () => Promise.reject(error);
      await runVerify();
      check(clear(), 'Unsuccessful recheck retained previous results');
    }

    let finish;
    verify = (args) => new Promise((resolve) => { finish = () => resolve(match(args)); });
    const pending = runVerify();
    document.querySelector('#ignore-case').click();
    finish();
    await pending;
    check(clear(), 'A late result was displayed after changing the settings');

    await pass();
    document.querySelector('[data-preset="raw"]').click();
    check(clear(), 'Changing filters retained the old verdict');

    showPage('fingerprint');
    await handleDrop(['photos'], null);
    await setSource('manifest', 'photos.json');
    await pass();
    fingerprint = { status: 'saved', fileCount: 1, totalBytes: 4, output: 'photos.json', algorithm: 'sha256', invalidatedReport: true };
    await createFingerprint();
    check(clear(), 'Replacing the reference fingerprint retained its old verdict');
    const output = document.querySelector('#fp-result');
    check(output.querySelector('button'), 'Missing fingerprint actions');
    await setSource('folder', 'another card');
    await pass();
    fingerprint = { ...fingerprint, output: 'outside/photos.json', invalidatedReport: false };
    await createFingerprint();
    check(!results.hidden, 'An unrelated save cleared the verification result');
    fingerprint = { ...fingerprint, output: 'offsite/photos.json', invalidatedReport: true };
    await createFingerprint();
    check(clear(), 'Saving into a checked backup retained its successful verdict');
    fingerprint = { status: 'unreadable', issues: [{ path: 'lost.mov', message: 'Read error' }] };
    await createFingerprint();
    check(output.textContent.includes('lost.mov') && !output.querySelector('button'), 'Incomplete fingerprint offered for verification');
  }

  window.addEventListener('load', async () => {
    try {
      await run();
      document.body.textContent = 'Unlost UI checks passed';
    } catch (error) {
      document.body.textContent = 'Unlost UI checks failed — ' + error.stack;
      console.error(error);
    }
  });
})();
