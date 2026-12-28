import { screen } from "@testing-library/react";
import { Route, Routes } from "react-router";
import { describe, expect, it } from "vitest";
import type { CollectionDetail } from "@/api/lists";
import { collectionUrl } from "@/lib/urls";
import { makeItem } from "@/test/fixtures";
import { mockApi, renderWithProviders } from "@/test/render";
import { CollectionPage } from "./CollectionPage";

const collection: CollectionDetail = {
  id: 4,
  library_id: 1,
  title: "Coast",
  summary: null,
  automatic: false,
  sort: "title",
  smart_filter: null,
  category: { id: 1, key: "other", title: "Other" },
  builtin: null,
  home_position: null,
  recommended_position: null,
  artwork: "automatic",
  icon: null,
  icon_color: null,
  item_count: 2,
  poster_url: "",
  backdrop_url: "",
  created_at: 0,
  updated_at: 0,
  items: [makeItem({ id: 7, title: "Reef" }), makeItem({ id: 8, title: "Tides", kind: "show" })],
};

describe("CollectionPage", () => {
  it.each([
    ["movies", "Movies", { kind: "movies" }],
    ["shows", "Shows", { kind: "shows" }],
    ["titles", "Titles", { kind: "shows", mixed: true }],
  ])("says %s and %s for a library of %o", async (noun, heading, library) => {
    mockApi({
      "GET /api/libraries": () => [
        { id: 1, name: "Library", paths: [], item_count: 2, created_at: 0, scanned_at: null, scanning: false, ...library },
      ],
      "GET /api/collections/4": () => collection,
    });
    renderWithProviders(
      <Routes>
        <Route path="/collection/:id" element={<CollectionPage />} />
      </Routes>,
      { route: collectionUrl(4) },
    );
    expect(await screen.findByText(`2 ${noun}`)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: heading })).toBeInTheDocument();
  });
});
