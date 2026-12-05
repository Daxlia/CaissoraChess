#!/usr/bin/env node
// Run once after `npx tauri android init` (and again after any re-init). It
//   1. copies the Stockfish binaries (src-tauri/android-libs/<abi>/libstockfish.so, fetched by
//      `node scripts/fetch-stockfish.mjs android-arm64 android-armv7`) into the generated project's jniLibs, and
//   2. makes Android EXTRACT native libraries to disk (extractNativeLibs=true + useLegacyPackaging),
//      which is the only way an app may execute a bundled binary on Android 10+ (it is started as a UCI child process).
// Idempotent: running it twice changes nothing the second time.

import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const LIBS = join(ROOT, "src-tauri", "android-libs");
const APP = join(ROOT, "src-tauri", "gen", "android", "app");
const fail = (m) => { console.error(`android-prepare: ${m}`); process.exit(1); };

if (!existsSync(APP)) fail("src-tauri/gen/android/app not found. Run `npx tauri android init` first.");

let copied = 0;
for (const abi of ["arm64-v8a", "armeabi-v7a"]) {
  const src = join(LIBS, abi, "libstockfish.so");
  if (!existsSync(src)) { console.warn(`android-prepare: ${src} missing (skipping ${abi}); run: node scripts/fetch-stockfish.mjs android-arm64 android-armv7`); continue; }
  const dstDir = join(APP, "src", "main", "jniLibs", abi);
  mkdirSync(dstDir, { recursive: true });
  copyFileSync(src, join(dstDir, "libstockfish.so"));
  copied++;
}
if (!copied) fail("no Stockfish binary for Android was found: nothing to package.");

// 1. AndroidManifest: <application android:extractNativeLibs="true" ...>
const manifestPath = join(APP, "src", "main", "AndroidManifest.xml");
let manifest = readFileSync(manifestPath, "utf8");
if (!/android:extractNativeLibs\s*=/.test(manifest)) {
  if (!/<application\b/.test(manifest)) fail("no <application> element in AndroidManifest.xml");
  manifest = manifest.replace(/<application\b/, '<application\n        android:extractNativeLibs="true"');
  writeFileSync(manifestPath, manifest);
  console.log("android-prepare: AndroidManifest.xml patched (extractNativeLibs=true)");
} else if (!/android:extractNativeLibs\s*=\s*"true"/.test(manifest)) {
  fail('AndroidManifest.xml sets extractNativeLibs to something other than "true"; fix it by hand.');
}

// 2. Gradle: android { packaging { jniLibs { useLegacyPackaging = true } } }
const gradlePath = join(APP, "build.gradle.kts");
let gradle = readFileSync(gradlePath, "utf8");
if (!/useLegacyPackaging\s*=\s*true/.test(gradle)) {
  if (!/^android\s*\{/m.test(gradle)) fail("no `android {` block in build.gradle.kts");
  gradle = gradle.replace(/^android\s*\{/m, "android {\n    packaging {\n        jniLibs {\n            useLegacyPackaging = true\n        }\n    }");
  writeFileSync(gradlePath, gradle);
  console.log("android-prepare: build.gradle.kts patched (useLegacyPackaging = true)");
}
console.log(`android-prepare: done (${copied} ABI(s) packaged).`);
