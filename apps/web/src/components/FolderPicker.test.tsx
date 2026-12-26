import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { apiError, mockApi, renderWithProviders } from "@/test/render";
import { folderAbove, FolderPicker } from "./FolderPicker";

/** A server with only these folders. */
function serve(there: string[]) {
  return mockApi({
    "POST /api/fs": (req) => {
      const { path } = req.body as { path: string | null };
      if (path != null && !there.includes(path)) return apiError(400, "bad_request", `cannot open ${path}`);
      return { path, parent: path && folderAbove(path), entries: [{ name: "Movies", path: "/srv/Movies" }] };
    },
  });
}

const box = () => screen.getByRole("textbox", { name: "Folder path" });

describe("FolderPicker", () => {
  it("knows the folder above another, on Windows and elsewhere", () => {
    expect(folderAbove("/srv/pley/recordings")).toBe("/srv/pley");
    expect(folderAbove("/srv/pley/")).toBe("/srv");
    expect(folderAbove("/srv")).toBe("/");
    expect(folderAbove("/")).toBeNull();
    expect(folderAbove("D:\\TV\\recordings")).toBe("D:\\TV");
    expect(folderAbove("D:\\TV")).toBe("D:\\");
    expect(folderAbove("D:\\")).toBeNull();
    expect(folderAbove("\\\\nas\\media\\tv")).toBe("\\\\nas\\media");
    expect(folderAbove("\\\\nas")).toBeNull();
    expect(folderAbove("recordings")).toBeNull();
  });

  it("opens at the nearest folder there when the one it starts from isn't", async () => {
    const requests = serve(["/srv"]);
    renderWithProviders(<FolderPicker open initialPath="/srv/pley/recordings" onClose={() => undefined} onSelect={() => undefined} />);
    expect(await screen.findByRole("button", { name: "Movies" })).toBeInTheDocument();
    expect(box()).toHaveValue("/srv");
    expect(requests.map((r) => (r.body as { path: string }).path)).toEqual(["/srv/pley/recordings", "/srv/pley", "/srv"]);
  });

  it("opens at the top when nothing of it is there, and says why a folder typed doesn't open", async () => {
    const user = userEvent.setup();
    serve([]);
    renderWithProviders(<FolderPicker open initialPath="nonsense" onClose={() => undefined} onSelect={() => undefined} />);
    expect(await screen.findByRole("button", { name: "Movies" })).toBeInTheDocument();
    await waitFor(() => expect(box()).toHaveValue(""));
    await user.type(box(), "/gone/away{Enter}");
    expect(await screen.findByText("Cannot open /gone/away")).toBeInTheDocument();
  });
});
