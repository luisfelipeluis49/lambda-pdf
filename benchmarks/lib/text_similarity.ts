/**
 * Word-level text similarity metrics (Jaccard index and Levenshtein ratio)
 * for comparing extracted text fidelity between PDF engines.
 */

const MAX_LEVENSHTEIN_TOKENS = 400;

function normalizeTokens(text: string): string[] {
  const normalized = text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
  if (normalized.length === 0) {
    return [];
  }
  return normalized.split(/\s+/);
}

function jaccardSimilarity(tokensA: string[], tokensB: string[]): number {
  if (tokensA.length === 0 && tokensB.length === 0) {
    return 1;
  }
  const setA = new Set(tokensA);
  const setB = new Set(tokensB);
  let intersection = 0;
  for (const token of setA) {
    if (setB.has(token)) {
      intersection++;
    }
  }
  const union = setA.size + setB.size - intersection;
  if (union === 0) {
    return 1;
  }
  return intersection / union;
}

function wordLevenshteinSimilarity(
  rawA: string[],
  rawB: string[],
): number {
  const a = rawA.length > MAX_LEVENSHTEIN_TOKENS
    ? rawA.slice(0, MAX_LEVENSHTEIN_TOKENS)
    : rawA;
  const b = rawB.length > MAX_LEVENSHTEIN_TOKENS
    ? rawB.slice(0, MAX_LEVENSHTEIN_TOKENS)
    : rawB;

  const maxLen = Math.max(a.length, b.length);
  if (maxLen === 0) {
    return 1;
  }

  // Ensure `short` is the shorter array to keep DP memory minimal.
  const [short, long] = a.length <= b.length ? [a, b] : [b, a];
  const m = short.length;
  const n = long.length;

  // Use banded DP when lengths are close enough; full two-row DP otherwise.
  // For <= 400 tokens, full two-row DP is at most 160,000 integer ops (< 1 ms)
  // and always returns the exact Levenshtein distance.
  let prev = new Uint16Array(m + 1);
  let curr = new Uint16Array(m + 1);
  for (let j = 0; j <= m; j++) {
    prev[j] = j;
  }

  for (let i = 1; i <= n; i++) {
    curr[0] = i;
    const longTok = long[i - 1];
    for (let j = 1; j <= m; j++) {
      const cost = longTok === short[j - 1] ? 0 : 1;
      const del = prev[j] + 1;
      const ins = curr[j - 1] + 1;
      const sub = prev[j - 1] + cost;
      let best = del < ins ? del : ins;
      if (sub < best) {
        best = sub;
      }
      curr[j] = best;
    }
    const tmp = prev;
    prev = curr;
    curr = tmp;
  }

  const distance = prev[m];
  return Math.max(0, 1 - distance / maxLen);
}

/**
 * Computes normalized word-level Jaccard and Levenshtein similarities in `[0, 1]`.
 * Levenshtein is capped to the first 400 tokens so very long documents remain instant.
 */
export function computeTextSimilarity(
  textA: string,
  textB: string,
): { jaccard: number; levenshtein: number } {
  const tokensA = normalizeTokens(textA);
  const tokensB = normalizeTokens(textB);
  const jaccard = jaccardSimilarity(tokensA, tokensB);
  const levenshtein = wordLevenshteinSimilarity(tokensA, tokensB);
  return {
    jaccard: Math.round(jaccard * 10000) / 10000,
    levenshtein: Math.round(levenshtein * 10000) / 10000,
  };
}
