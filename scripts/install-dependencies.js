/**
 * `npm install` is npm's standard dependency-install command. This small
 * wrapper additionally supports the documented `npm run install` shorthand
 * without recursively invoking this package's install lifecycle hook.
 */
const { spawnSync } = require('child_process');

// During `npm install`/`npm ci`, npm executes the lifecycle hook named
// "install". During `npm run install`, npm reports the command as "run".
// Only the latter should start a nested dependency installation.
if (process.env.npm_command !== 'run') {
  console.log('[install] Dependencies were installed by npm. For a clean locked install, run npm ci.');
  process.exit(0);
}

const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
console.log('[install] Installing the dependency versions locked in package-lock.json...');
const result = spawnSync(npm, ['ci', '--ignore-scripts'], { stdio: 'inherit' });
process.exit(result.status === null ? 1 : result.status);
