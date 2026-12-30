import { test } from "node:test";
import assert from "node:assert/strict";
import QRCode from "qrcode";
import jsQR from "jsqr";

test("Android session JSON survives a QR image round trip", () => {
  const raw = JSON.stringify({
    v: 1,
    proto: "ftp",
    host: "192.168.1.12",
    port: 2121,
    sid: "mock",
    user: "qrflux",
    pass: "fixture-only",
    code: "318 005",
    exp: Math.floor(Date.now() / 1000) + 600,
    files: [{ name: "photo 1.jpg", size: 8192 }],
    total: 8192,
  });
  const { modules } = QRCode.create(raw, { errorCorrectionLevel: "M" });
  const width = (modules.size + 8) * 6;
  const rgba = new Uint8ClampedArray(width * width * 4).fill(255);
  for (let y = 0; y < width; y++)
    for (let x = 0; x < width; x++) {
      const row = Math.floor(y / 6) - 4,
        col = Math.floor(x / 6) - 4;
      if (
        row >= 0 &&
        col >= 0 &&
        row < modules.size &&
        col < modules.size &&
        modules.get(row, col)
      ) {
        const start = 4 * (y * width + x);
        rgba.fill(0, start, start + 3);
      }
    }
  assert.equal(jsQR(rgba, width, width)?.data, raw);
});
