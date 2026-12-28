// Client-side mirror of the server preset password generator in
// hl-inspect/src/presets/password.rs and the /api/presets/password bounds
// in homelab-d: the same URL, shell, and .env safe alphabet, default
// length 32, and 12 to 128 character bounds. The onboarding wizard uses
// it for inline Generate buttons so strong values never leave the
// browser through a daemon round trip.

(function () {
  const ALPHABET =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  const DEFAULT_LENGTH = 32;
  const MIN_LENGTH = 12;
  const MAX_LENGTH = 128;

  // The alphabet is 64 characters, so one random byte per character maps
  // uniformly: 256 is a whole multiple of 64.
  function generate(length) {
    const size = Math.min(
      Math.max(Number(length) || DEFAULT_LENGTH, MIN_LENGTH),
      MAX_LENGTH,
    );
    const bytes = new Uint8Array(size);
    crypto.getRandomValues(bytes);
    let password = "";
    for (let index = 0; index < size; index += 1)
      password += ALPHABET[bytes[index] % ALPHABET.length];
    return password;
  }

  window.hlWizardPassword = { generate: generate };
})();
