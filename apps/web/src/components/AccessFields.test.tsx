import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { Library } from "@/api/types";
import { mockApi, renderWithProviders } from "@/test/render";
import { AccessFields } from "./AccessFields";

function library(id: number, name: string, kind: Library["kind"], mixed?: boolean): Library {
  return { id, name, kind, mixed, paths: [], item_count: 0, created_at: 0, scanned_at: null, scanning: false };
}

describe("AccessFields", () => {
  it("draws a mixed library with its own icon, whatever its kind", async () => {
    mockApi({
      "GET /api/libraries": () => [library(1, "Movies", "movies"), library(2, "TV", "shows"), library(3, "Docs", "shows", true)],
    });
    const value = { all_libraries: false, library_ids: [], max_age: null, max_age_system: null, show_labels: [], hide_labels: [] };
    renderWithProviders(<AccessFields value={value} onChange={() => {}} idPrefix="test" />);
    const icon = async (name: string) => (await screen.findByText(name)).closest("label")?.querySelector("svg")?.classList;
    expect(await icon("Movies")).toContain("lucide-clapperboard");
    expect(await icon("TV")).toContain("lucide-tv");
    expect(await icon("Docs")).toContain("lucide-library-big");
  });
});
