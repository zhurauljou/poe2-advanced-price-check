'use strict';
const { execFileSync } = require('child_process');
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');

const ROOT = path.resolve(__dirname, '..');
const CARGO_TOML = path.join(ROOT, 'src-tauri', 'Cargo.toml');
const NSI_SCRIPT = path.join(ROOT, 'installer', 'rust-installer.nsi');
const DIST_DIR = path.join(ROOT, 'dist');
const EXE_SOURCE = path.join(ROOT, 'src-tauri', 'target', 'release', 'poe2-price-checker.exe');
const ICON_SOURCE = path.join(ROOT, 'assets', 'icon.ico');

function readCargoVersion() {
  const txt = fs.readFileSync(CARGO_TOML, 'utf8');
  const m = txt.match(/^version\s*=\s*"([^"]+)"/m);
  if (!m) throw new Error('Could not read version from src-tauri/Cargo.toml');
  return m[1];
}

function findMakensis() {
  try {
    const out = execFileSync('where', ['makensis.exe'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
    const first = out.split(/\r?\n/).find(Boolean);
    if (first && fs.existsSync(first)) return first;
  } catch {}

  const cacheRoot = path.join(process.env.LOCALAPPDATA || '', 'electron-builder', 'Cache');
  if (fs.existsSync(cacheRoot)) {
    for (const d of fs.readdirSync(cacheRoot)) {
      if (!d.startsWith('nsis-')) continue;
      const dir = path.join(cacheRoot, d);
      for (const sub of fs.readdirSync(dir)) {
        const cand = path.join(dir, sub, 'makensis.exe');
        if (fs.existsSync(cand)) return cand;
      }
    }
  }
  throw new Error('makensis.exe not found in PATH or electron-builder cache');
}

function main() {
  const version = readCargoVersion();
  if (!fs.existsSync(EXE_SOURCE)) {
    throw new Error(`Release binary missing: ${EXE_SOURCE} — run cargo build --release first`);
  }
  fs.mkdirSync(DIST_DIR, { recursive: true });

  const artifact = `PoE-2-Price-Checker-Setup-${version}.exe`;
  const outFile = path.join(DIST_DIR, artifact);
  const makensis = findMakensis();

  console.log(`Building NSIS installer v${version} using ${makensis}`);
  execFileSync(
    makensis,
    [
      `/DVERSION=${version}`,
      `/DEXE_SOURCE=${EXE_SOURCE}`,
      `/DICON_SOURCE=${ICON_SOURCE}`,
      `/DOUT_FILE=${outFile}`,
      NSI_SCRIPT,
    ],
    { stdio: 'inherit' },
  );

  const buf = fs.readFileSync(outFile);
  const sha512 = crypto.createHash('sha512').update(buf).digest('base64');
  const size = buf.length;
  const latestYml = [
    `version: ${version}`,
    'files:',
    `  - url: ${artifact}`,
    `    sha512: ${sha512}`,
    `    size: ${size}`,
    `path: ${artifact}`,
    `sha512: ${sha512}`,
    `releaseDate: '${new Date().toISOString()}'`,
    '',
  ].join('\n');

  const ymlPath = path.join(DIST_DIR, 'latest.yml');
  fs.writeFileSync(ymlPath, latestYml, 'utf8');

  console.log(`Installer: ${outFile} (${(size / 1048576).toFixed(2)} MB)`);
  console.log(`Metadata:  ${ymlPath}`);
}

main();
