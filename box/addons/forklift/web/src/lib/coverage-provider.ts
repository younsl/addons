import type { CoverageProvider } from "@/services/v1/openapi-types";

export function providerLabel(provider: CoverageProvider | undefined): string {
  return provider === "github" ? "GitHub" : "GitLab";
}

// blobURL points at one file on one ref in the Git host's web UI. Each path
// segment is encoded on its own so a branch like "release/1.2" keeps its
// slashes, which are what makes the URL address the right ref rather than a
// nested one.
export function blobURL(
  provider: CoverageProvider | undefined,
  webURL: string,
  ref: string,
  path: string,
): string {
  const encode = (value: string) => value.split("/").map(encodeURIComponent).join("/");
  const blob = provider === "github" ? "blob" : "-/blob";
  return `${webURL.replace(/\/+$/, "")}/${blob}/${encode(ref)}/${encode(path)}`;
}
