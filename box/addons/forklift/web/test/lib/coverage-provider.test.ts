import { describe, expect, it } from "vitest";

import { blobURL, providerLabel } from "@/lib/coverage-provider";

describe("coverage provider", () => {
  it("labels the provider, GitLab when unknown", () => {
    expect(providerLabel("github")).toBe("GitHub");
    expect(providerLabel("gitlab")).toBe("GitLab");
    expect(providerLabel(undefined)).toBe("GitLab");
  });

  it("builds each provider's blob URL", () => {
    expect(blobURL("gitlab", "https://gitlab.example.com/team/app/", "release/1.2", ".gitlab-ci.yml")).toBe(
      "https://gitlab.example.com/team/app/-/blob/release/1.2/.gitlab-ci.yml",
    );
    expect(
      blobURL("github", "https://github.example.com/team/app", "feature/x y", ".github/workflows/ci.yml"),
    ).toBe("https://github.example.com/team/app/blob/feature/x%20y/.github/workflows/ci.yml");
  });
});
