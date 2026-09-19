/**
 * Fail early with actionable setup errors instead of failing part way through
 * a Tauri build after native downloads have started.
 */
const { spawnSync } = require('child_process');

const problems = [];

if (process.platform !== 'win32') {
  problems.push('Nexus Asset Manager currently builds Windows installers only.');
}

const major = Number.parseInt(process.versions.node.split('.')[0], 10);
if (!Number.isFinite(major) || major < 18) {
  problems.push(`Node.js 18 or later is required (found ${process.version}).`);
}

function requireCommand(command, description) {
  const result = spawnSync(command, ['--version'], { encoding: 'utf8' });
  if (result.error || result.status !== 0) {
    problems.push(`${description} is required but was not found on PATH.`);
  }
}

requireCommand('cargo', 'Rust stable with the MSVC toolchain');
requireCommand('tar', 'The Windows tar command');

if (problems.length) {
  console.error('Cannot build Nexus Asset Manager:');
  for (const problem of problems) console.error(`- ${problem}`);
  console.error('See README.md#build-from-source for the complete setup.');
  process.exit(1);
}
