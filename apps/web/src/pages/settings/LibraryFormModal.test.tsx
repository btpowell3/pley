import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Library } from "@/api/types";
import { apiError, mockApi, renderWithProviders } from "@/test/render";
import { LibraryFormModal } from "./LibraryFormModal";

const films: Library = {
  id: 1,
  name: "Films",
  kind: "movies",
  paths: ["/media/films"],
  item_count: 0,
  created_at: 0,
  scanned_at: null,
  scanning: false,
  tmdb_collections: true,
};

function serve() {
  return mockApi({
    "POST /api/fs": () => ({ path: null, parent: null, entries: [] }),
    "PATCH /api/libraries/1": (req) => ({ ...films, ...(req.body as object) }),
    "POST /api/libraries": (req) => ({ ...films, id: 2, ...(req.body as object) }),
  });
}

const sent = (requests: ReturnType<typeof serve>, method: string) => requests.find((r) => r.method === method)?.body;

/** The dialog for `library`, opened as Settings opens it: it takes the library's values as it opens. */
function opened(library: Library) {
  const view = renderWithProviders(<LibraryFormModal open={false} onClose={vi.fn()} library={library} />);
  view.rerender(<LibraryFormModal open onClose={vi.fn()} library={library} />);
}

describe("LibraryFormModal", () => {
  it("keeps a type with each folder when converting an existing library", async () => {
    const user = userEvent.setup();
    const requests = serve();
    opened({ ...films, kind: "shows", paths: ["/media/films", "/media/tv"] });
    await user.click(await screen.findByRole("checkbox", { name: "Mixed" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Type for /media/films" }), "movies");
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(sent(requests, "PATCH")).toEqual({
      name: "Films", paths: ["/media/films", "/media/tv"], folder_kinds: ["movies", "shows"],
    }));
  });

  it("detects both kinds in one folder by default", async () => {
    const user = userEvent.setup();
    const requests = serve();
    renderWithProviders(<LibraryFormModal open onClose={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "Mixed" }));
    expect(screen.getByRole("combobox")).toHaveValue("auto");
    await user.type(screen.getByRole("textbox", { name: "Folder path" }), "/media/docs");
    await user.click(screen.getByRole("button", { name: "Add library" }));
    await waitFor(() => expect(requests.find((r) => r.method === "POST" && r.path === "/api/libraries")?.body).toMatchObject({
      paths: ["/media/docs"], folder_kinds: ["auto"],
    }));
  });

  it("creates a mixed library with an explicitly typed manual path", async () => {
    const user = userEvent.setup();
    const requests = serve();
    renderWithProviders(<LibraryFormModal open onClose={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "Mixed" }));
    await user.type(screen.getByRole("textbox", { name: "Folder path" }), "/media/docs");
    await user.selectOptions(screen.getByRole("combobox"), "movies");
    await user.click(screen.getByText("Add", { exact: true }));
    await user.click(screen.getByRole("button", { name: "Add library" }));
    await waitFor(() => expect(requests.find((r) => r.method === "POST" && r.path === "/api/libraries")?.body).toMatchObject({
      name: "Mixed", paths: ["/media/docs"], folder_kinds: ["movies"],
    }));
  });

  it("brings into sight why a library wasn't added", async () => {
    const user = userEvent.setup();
    const seen = vi.spyOn(Element.prototype, "scrollIntoView");
    mockApi({
      "POST /api/fs": () => ({ path: null, parent: null, entries: [] }),
      "POST /api/libraries": () => apiError(409, "recordings_folder", "/media/films holds Live TV's recordings, or is in their folder"),
    });
    renderWithProviders(<LibraryFormModal open onClose={vi.fn()} />);
    await user.type(screen.getByRole("textbox", { name: "Folder path" }), "/media/films");
    await user.click(screen.getByRole("button", { name: "Add library" }));
    const why = await screen.findByRole("alert");
    expect(why).toHaveTextContent("/media/films holds Live TV's recordings");
    expect(seen.mock.contexts).toContain(why);
    seen.mockRestore();
  });

  it("shows why it wasn't saved also after the question about collections", async () => {
    const user = userEvent.setup();
    mockApi({
      "GET /api/libraries": () => [films],
      "PATCH /api/libraries/1": () => apiError(409, "recordings_folder", "/media/films holds Live TV's recordings, or is in their folder"),
    });
    opened(films);
    await user.click(await screen.findByRole("switch", { name: "Make collections from TMDB" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    await user.click(await screen.findByRole("button", { name: "Remove" }));
    // The form opens again, on the reason rather than on its first field.
    await waitFor(() => expect(screen.getByRole("alert")).toHaveFocus());
  });

  it("warns when Mixed is chosen, and not again once saved", async () => {
    const user = userEvent.setup();
    serve();
    const { unmount } = renderWithProviders(<LibraryFormModal open onClose={vi.fn()} />);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Mixed" }));
    expect(screen.getByRole("alert")).toHaveTextContent("issues with detection and metadata matching");
    await user.click(screen.getByRole("button", { name: "Movies" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    unmount();

    opened({ ...films, mixed: true, folder_kinds: ["auto"] });
    expect(await screen.findByRole("checkbox", { name: "Mixed" })).toBeChecked();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("explains Mixed in an existing library, and warns once it is chosen", async () => {
    const user = userEvent.setup();
    serve();
    opened(films);
    expect(await screen.findByText("Keeps movies and TV shows together in one library.")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    await user.click(screen.getByRole("checkbox", { name: "Mixed" }));
    expect(screen.getByRole("alert")).toHaveTextContent("issues with detection and metadata matching");
  });

  it("turns off a film library's collections from TMDB once that is confirmed", async () => {
    const user = userEvent.setup();
    const requests = serve();
    opened(films);
    const toggle = await screen.findByRole("switch", { name: "Make collections from TMDB" });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    await user.click(toggle);
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Remove collections from TMDB?")).toBeInTheDocument();
    expect(sent(requests, "PATCH")).toBeUndefined();
    await user.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(sent(requests, "PATCH")).toEqual({ name: "Films", paths: ["/media/films"], tmdb_collections: false }));
  });

  it("sends nothing when turning them off is canceled, and goes back to the form", async () => {
    const user = userEvent.setup();
    const requests = serve();
    opened(films);
    await user.click(await screen.findByRole("switch", { name: "Make collections from TMDB" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    await screen.findByText("Remove collections from TMDB?");
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await screen.findByRole("button", { name: "Save changes" })).toBeInTheDocument();
    expect(sent(requests, "PATCH")).toBeUndefined();
  });

  it("asks nothing when turning them on", async () => {
    const user = userEvent.setup();
    const requests = serve();
    opened({ ...films, tmdb_collections: false });
    await user.click(await screen.findByRole("switch", { name: "Make collections from TMDB" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(sent(requests, "PATCH")).toEqual({ name: "Films", paths: ["/media/films"], tmdb_collections: true }));
    expect(screen.queryByText("Remove collections from TMDB?")).not.toBeInTheDocument();
  });

  it("leaves the switch out of a save that doesn't change it", async () => {
    const user = userEvent.setup();
    const requests = serve();
    opened({ ...films, tmdb_collections: false });
    expect(await screen.findByRole("switch", { name: "Make collections from TMDB" })).toHaveAttribute("aria-checked", "false");
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(sent(requests, "PATCH")).toEqual({ name: "Films", paths: ["/media/films"] }));
  });

  it("says that a library made mixed stays so, before it is saved", async () => {
    const user = userEvent.setup();
    serve();
    opened(films);
    const mixed = await screen.findByRole("checkbox", { name: "Mixed" });
    expect(screen.queryByText("Once saved, this can't be undone.")).not.toBeInTheDocument();
    await user.click(mixed);
    expect(screen.getByText("Once saved, this can't be undone.")).toBeInTheDocument();
  });

  it("turns off a new mixed library's collections from TMDB", async () => {
    const user = userEvent.setup();
    const requests = serve();
    renderWithProviders(<LibraryFormModal open onClose={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "Mixed" }));
    await user.click(screen.getByRole("switch", { name: "Make collections from TMDB" }));
    await user.type(screen.getByRole("textbox", { name: "Folder path" }), "/media/docs");
    await user.click(screen.getByRole("button", { name: "Add library" }));
    await waitFor(() => expect(requests.find((r) => r.method === "POST" && r.path === "/api/libraries")?.body).toMatchObject({
      folder_kinds: ["auto"], tmdb_collections: false,
    }));
  });

  it("shows the switch for libraries that hold films only", async () => {
    serve();
    opened({ ...films, kind: "shows" });
    expect(await screen.findByRole("button", { name: "Save changes" })).toBeInTheDocument();
    expect(screen.queryByRole("switch")).not.toBeInTheDocument();
  });
});
