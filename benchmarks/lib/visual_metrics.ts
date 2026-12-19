/**
 * Visual PDF comparison powered by `pdftoppm`, ImageMagick (`convert`/`compare`),
 * and pure-TypeScript 8x8 windowed luminance SSIM + pixel RMSE similarity.
 */

import { join } from "node:path";

const textDecoder = new TextDecoder("utf-8", { fatal: false });
const SSIM_C1 = (0.01 * 255) ** 2; // 6.5025
const SSIM_C2 = (0.03 * 255) ** 2; // 58.5225
const WINDOW_SIZE = 8;

interface GrayscaleImage {
  readonly width: number;
  readonly height: number;
  readonly luma: Float32Array;
}

function round4(n: number): number {
  if (!Number.isFinite(n)) {
    return 0;
  }
  return Math.round(n * 10000) / 10000;
}

async function runCmd(
  cmd: string,
  args: string[],
  allowExitCodes: readonly number[] = [0],
): Promise<number> {
  const output = await new Deno.Command(cmd, {
    args,
    stdout: "piped",
    stderr: "piped",
  }).output();
  if (!allowExitCodes.includes(output.code)) {
    const stderr = textDecoder.decode(output.stderr).trim();
    throw new Error(
      `${cmd} ${args.join(" ")} failed (exit ${output.code}): ${stderr}`,
    );
  }
  return output.code;
}

/**
 * Decodes a binary PPM (`P6`) buffer directly into a BT.601 luminance plane.
 */
function decodePpmToLuminance(data: Uint8Array): GrayscaleImage {
  let pos = 0;
  const len = data.length;

  function readToken(): string {
    while (pos < len) {
      const b = data[pos];
      if (b === 35 /* '#' */) {
        while (pos < len && data[pos] !== 10 /* '\n' */) {
          pos++;
        }
        continue;
      }
      if (b === 32 || b === 9 || b === 10 || b === 13) {
        pos++;
        continue;
      }
      break;
    }
    const start = pos;
    while (pos < len) {
      const b = data[pos];
      if (b === 32 || b === 9 || b === 10 || b === 13 || b === 35) {
        break;
      }
      pos++;
    }
    return new TextDecoder("ascii").decode(data.subarray(start, pos));
  }

  const magic = readToken();
  if (magic !== "P6") {
    throw new Error(`Unsupported PPM format "${magic}" (expected P6).`);
  }
  const width = Number.parseInt(readToken(), 10);
  const height = Number.parseInt(readToken(), 10);
  const maxVal = Number.parseInt(readToken(), 10);
  if (
    !Number.isInteger(width) ||
    !Number.isInteger(height) ||
    width <= 0 ||
    height <= 0 ||
    !Number.isInteger(maxVal) ||
    maxVal <= 0
  ) {
    throw new Error(
      `Invalid PPM header: ${width}x${height}, maxVal=${maxVal}.`,
    );
  }

  // Exactly one whitespace byte separates maxVal from binary pixel payload.
  if (pos < len) {
    pos++;
  }

  const scale = maxVal === 255 ? 1 : 255 / maxVal;
  const pixelCount = width * height;
  const luma = new Float32Array(pixelCount);

  if (maxVal <= 255) {
    for (let i = 0; i < pixelCount; i++) {
      const off = pos + i * 3;
      const r = data[off] ?? 255;
      const g = data[off + 1] ?? 255;
      const b = data[off + 2] ?? 255;
      luma[i] = (0.299 * r + 0.587 * g + 0.114 * b) * scale;
    }
  } else {
    for (let i = 0; i < pixelCount; i++) {
      const off = pos + i * 6;
      const r = ((data[off] ?? 0) << 8) | (data[off + 1] ?? 0);
      const g = ((data[off + 2] ?? 0) << 8) | (data[off + 3] ?? 0);
      const b = ((data[off + 4] ?? 0) << 8) | (data[off + 5] ?? 0);
      luma[i] = (0.299 * r + 0.587 * g + 0.114 * b) * scale;
    }
  }

  return { width, height, luma };
}

function padToWhite(
  img: GrayscaleImage,
  targetW: number,
  targetH: number,
): Float32Array {
  if (img.width === targetW && img.height === targetH) {
    return img.luma;
  }
  const out = new Float32Array(targetW * targetH);
  out.fill(255);
  for (let y = 0; y < img.height; y++) {
    const srcOff = y * img.width;
    const dstOff = y * targetW;
    out.set(img.luma.subarray(srcOff, srcOff + img.width), dstOff);
  }
  return out;
}

/**
 * Computes pure-TS 8x8 windowed luminance SSIM (Wang et al. 2004) and
 * normalized pixel RMSE similarity (`1 - RMSE / 255`).
 */
function computeSsimAndRmse(
  imgA: GrayscaleImage,
  imgB: GrayscaleImage,
): { ssim: number; rmseSimilarity: number } {
  const width = Math.max(imgA.width, imgB.width);
  const height = Math.max(imgA.height, imgB.height);
  const a = padToWhite(imgA, width, height);
  const b = padToWhite(imgB, width, height);

  const totalPixels = width * height;
  let sqErrSum = 0;
  for (let i = 0; i < totalPixels; i++) {
    const diff = a[i] - b[i];
    sqErrSum += diff * diff;
  }
  const rmse = Math.sqrt(sqErrSum / totalPixels);
  const rmseSimilarity = Math.max(0, Math.min(1, 1 - rmse / 255));

  let ssimSum = 0;
  let windowCount = 0;

  for (let y = 0; y < height; y += WINDOW_SIZE) {
    const wy = Math.min(WINDOW_SIZE, height - y);
    for (let x = 0; x < width; x += WINDOW_SIZE) {
      const wx = Math.min(WINDOW_SIZE, width - x);
      const n = wx * wy;
      if (n < 4) {
        continue;
      }

      let sumA = 0;
      let sumB = 0;
      for (let dy = 0; dy < wy; dy++) {
        const row = (y + dy) * width + x;
        for (let dx = 0; dx < wx; dx++) {
          sumA += a[row + dx];
          sumB += b[row + dx];
        }
      }
      const meanA = sumA / n;
      const meanB = sumB / n;

      let varA = 0;
      let varB = 0;
      let covAB = 0;
      for (let dy = 0; dy < wy; dy++) {
        const row = (y + dy) * width + x;
        for (let dx = 0; dx < wx; dx++) {
          const da = a[row + dx] - meanA;
          const db = b[row + dx] - meanB;
          varA += da * da;
          varB += db * db;
          covAB += da * db;
        }
      }
      const denomN = n > 1 ? n - 1 : 1;
      varA /= denomN;
      varB /= denomN;
      covAB /= denomN;

      const numerator = (2 * meanA * meanB + SSIM_C1) * (2 * covAB + SSIM_C2);
      const denominator = (meanA * meanA + meanB * meanB + SSIM_C1) *
        (varA + varB + SSIM_C2);
      ssimSum += denominator === 0 ? 1 : numerator / denominator;
      windowCount++;
    }
  }

  const ssim = windowCount === 0
    ? 1
    : Math.max(0, Math.min(1, ssimSum / windowCount));
  return {
    ssim: round4(ssim),
    rmseSimilarity: round4(rmseSimilarity),
  };
}

/**
 * Renders page 1 of both PDFs at 150 DPI, computes SSIM & RMSE similarity,
 * and saves side-by-side PNG previews + ImageMagick diff image in `previewDir`.
 */
export async function comparePdfVisuals(
  lambdaPdfBytes: Uint8Array,
  chromiumPdfBytes: Uint8Array,
  previewDir: string,
  id: string,
): Promise<{
  ssim: number;
  rmseSimilarity: number;
  previewLambdaPdf: string;
  previewChromium: string;
  previewDiff: string;
}> {
  await Deno.mkdir(previewDir, { recursive: true });
  const tempDir = await Deno.makeTempDir({ prefix: "lambda-pdf-vis-" });

  try {
    const lambdaPdfPath = join(tempDir, "lambda.pdf");
    const chromiumPdfPath = join(tempDir, "chromium.pdf");
    await Promise.all([
      Deno.writeFile(lambdaPdfPath, lambdaPdfBytes),
      Deno.writeFile(chromiumPdfPath, chromiumPdfBytes),
    ]);

    const lambdaPpmPrefix = join(tempDir, "lambda-ppm");
    const chromiumPpmPrefix = join(tempDir, "chromium-ppm");
    const lambdaPngPrefix = join(tempDir, "lambda-png");
    const chromiumPngPrefix = join(tempDir, "chromium-png");

    await Promise.all([
      runCmd("pdftoppm", [
        "-f",
        "1",
        "-l",
        "1",
        "-r",
        "150",
        "-singlefile",
        lambdaPdfPath,
        lambdaPpmPrefix,
      ]),
      runCmd("pdftoppm", [
        "-f",
        "1",
        "-l",
        "1",
        "-r",
        "150",
        "-singlefile",
        chromiumPdfPath,
        chromiumPpmPrefix,
      ]),
      runCmd("pdftoppm", [
        "-f",
        "1",
        "-l",
        "1",
        "-r",
        "150",
        "-png",
        "-singlefile",
        lambdaPdfPath,
        lambdaPngPrefix,
      ]),
      runCmd("pdftoppm", [
        "-f",
        "1",
        "-l",
        "1",
        "-r",
        "150",
        "-png",
        "-singlefile",
        chromiumPdfPath,
        chromiumPngPrefix,
      ]),
    ]);

    const [lambdaPpm, chromiumPpm] = await Promise.all([
      Deno.readFile(`${lambdaPpmPrefix}.ppm`),
      Deno.readFile(`${chromiumPpmPrefix}.ppm`),
    ]);

    const imgA = decodePpmToLuminance(lambdaPpm);
    const imgB = decodePpmToLuminance(chromiumPpm);
    const { ssim, rmseSimilarity } = computeSsimAndRmse(imgA, imgB);

    const outLambdaName = `${id}-lambda-pdf.png`;
    const outChromiumName = `${id}-chromium.png`;
    const outDiffName = `${id}-diff.png`;
    const outLambdaPath = join(previewDir, outLambdaName);
    const outChromiumPath = join(previewDir, outChromiumName);
    const outDiffPath = join(previewDir, outDiffName);

    const maxW = Math.max(imgA.width, imgB.width);
    const maxH = Math.max(imgA.height, imgB.height);
    const extentArg = `${maxW}x${maxH}`;
    const lambdaNormPng = join(tempDir, "lambda-norm.png");
    const chromiumNormPng = join(tempDir, "chromium-norm.png");
    const rawDiffPng = join(tempDir, "diff-raw.png");

    await Promise.all([
      runCmd("convert", [
        `${lambdaPngPrefix}.png`,
        "-background",
        "white",
        "-gravity",
        "northwest",
        "-extent",
        extentArg,
        lambdaNormPng,
      ]),
      runCmd("convert", [
        `${chromiumPngPrefix}.png`,
        "-background",
        "white",
        "-gravity",
        "northwest",
        "-extent",
        extentArg,
        chromiumNormPng,
      ]),
    ]);

    // ImageMagick `compare` exits 0 for identical images and 1 when pixels differ.
    await runCmd(
      "compare",
      [
        "-metric",
        "AE",
        "-highlight-color",
        "#ef4444",
        "-lowlight-color",
        "white",
        chromiumNormPng,
        lambdaNormPng,
        rawDiffPng,
      ],
      [0, 1],
    );

    await Promise.all([
      runCmd("convert", [
        `${lambdaPngPrefix}.png`,
        "-resize",
        "800x>",
        outLambdaPath,
      ]),
      runCmd("convert", [
        `${chromiumPngPrefix}.png`,
        "-resize",
        "800x>",
        outChromiumPath,
      ]),
      runCmd("convert", [
        rawDiffPng,
        "-resize",
        "800x>",
        outDiffPath,
      ]),
    ]);

    return {
      ssim,
      rmseSimilarity,
      previewLambdaPdf: `assets/previews/${outLambdaName}`,
      previewChromium: `assets/previews/${outChromiumName}`,
      previewDiff: `assets/previews/${outDiffName}`,
    };
  } finally {
    try {
      await Deno.remove(tempDir, { recursive: true });
    } catch {
      // Ignore temp cleanup error.
    }
  }
}
