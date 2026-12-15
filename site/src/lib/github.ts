// Release and star data read from the GitHub API at build time, so the page is right
// without JavaScript. The page script refreshes the same values in the browser.

export const repo = "JINZIPING/slate";
export const repoUrl = `https://github.com/${repo}`;
export const releasesUrl = `${repoUrl}/releases`;
export const latestUrl = `${releasesUrl}/latest`;

export interface Release {
  version: string | null;
  macUrl: string;
  windowsUrl: string;
}

async function api<T>(path: string): Promise<T | null> {
  try {
    const headers: Record<string, string> = { Accept: "application/vnd.github+json" };
    // Optional: a token in the build environment avoids the anonymous rate limit.
    if (process.env.GITHUB_TOKEN) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
    const res = await fetch(`https://api.github.com/repos/${repo}${path}`, { headers });
    return res.ok ? ((await res.json()) as T) : null;
  } catch {
    return null;
  }
}

/** The newest stable release (releases/latest skips drafts and prereleases). */
export async function getRelease(): Promise<Release> {
  const rel = await api<{ tag_name: string; assets: { name: string; browser_download_url: string }[] }>(
    "/releases/latest",
  );
  const find = (re: RegExp) => rel?.assets.find((a) => re.test(a.name))?.browser_download_url;
  return {
    version: rel?.tag_name ?? null,
    macUrl: find(/\.dmg$/i) ?? latestUrl,
    windowsUrl: find(/-setup\.exe$/i) ?? latestUrl,
  };
}

export async function getStars(): Promise<number | null> {
  const info = await api<{ stargazers_count: number }>("");
  return info?.stargazers_count ?? null;
}
