import { waitFor } from "@testing-library/react";
import { Route, Routes } from "react-router";
import { expect, it } from "vitest";
import { makeItem } from "@/test/fixtures";
import { LocationDisplay, mockApi, renderWithProviders } from "@/test/render";
import { ItemPage } from "./ItemPage";

it("opens Live TV's recordings for one, which has no page of its own", async () => {
  mockApi({ "GET /api/items/5": () => ({ ...makeItem({ id: 5 }), files: [], live_recording: true }) });
  const { getByTestId } = renderWithProviders(
    <>
      <Routes>
        <Route path="/item/:id" element={<ItemPage />} />
        <Route path="/live" element={null} />
      </Routes>
      <LocationDisplay />
    </>,
    { route: "/item/5" },
  );
  await waitFor(() => expect(getByTestId("location")).toHaveTextContent("/live?view=recordings"));
});
