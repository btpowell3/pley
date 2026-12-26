import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { Channel, Program } from "@/api/livetv";
import { makeRecording, makeRecordingRule } from "@/test/fixtures";
import { apiError, mockApi, renderWithProviders } from "@/test/render";
import { ProgramModal } from "./ProgramModal";

const channel: Channel = {
  id: 1,
  source_id: 1,
  source_uid: "src",
  name: "News",
  number: "1",
  group: "News",
  logo: null,
  favorite: false,
  has_guide: true,
  now: null,
  next: null,
};

/** A program to come of the guide. */
const program = (overrides: Partial<Program> = {}): Program => ({
  channel_id: 1,
  start: 1_900_000_000,
  stop: 1_900_001_800,
  title: "Quiz Night",
  subtitle: null,
  description: null,
  categories: [],
  image: null,
  season: null,
  episode: null,
  is_new: false,
  is_live: false,
  rating: null,
  recording: null,
  series_rule: false,
  ...overrides,
});

const summary = { allowed: true, available: true, can_record: true, has_recordings: true, why_not_record: null };

describe("ProgramModal", () => {
  it("says at once why a recording didn't go, and after the dialog is closed too", async () => {
    const user = userEvent.setup();
    let asked = 0;
    let answer: (response: Response) => void = () => undefined;
    mockApi({
      "GET /api/live": () => summary,
      // Asked again once the server has answered: it takes its time.
      "GET /api/live/recordings": () => (asked++ ? new Promise(() => undefined) : []),
      "GET /api/live/rules": () => [],
      "POST /api/live/recordings": () => new Promise((resolve) => (answer = resolve)),
    });
    const modal = (open: boolean) => <ProgramModal channel={open ? channel : null} program={program()} onClose={() => undefined} />;
    const view = renderWithProviders(modal(true));
    await user.click(await screen.findByRole("button", { name: "Record" }));
    answer(apiError(409, "too_many_recordings", "an account has at most 200 recordings to come"));
    expect(await screen.findByRole("alert")).toHaveTextContent("as many recordings to come as it can");
    expect(asked).toBe(2);
    view.unmount();

    asked = 0;
    const again = renderWithProviders(modal(true));
    await user.click(await screen.findByRole("button", { name: "Record" }));
    again.rerender(modal(false));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    answer(apiError(409, "too_many_recordings", "an account has at most 200 recordings to come"));
    expect(await screen.findByRole("alert")).toHaveTextContent("as many recordings to come as it can");
  });

  it("no longer says it will be recorded once it is canceled", async () => {
    const user = userEvent.setup();
    let list = [makeRecording({ id: 7 })];
    const requests = mockApi({
      "GET /api/live": () => summary,
      "GET /api/live/recordings": () => list,
      "GET /api/live/rules": () => [],
      "DELETE /api/live/recordings/7": () => {
        list = [];
        return undefined;
      },
    });
    // As the guide marked it when the dialog opened.
    renderWithProviders(<ProgramModal channel={channel} program={program({ recording: "scheduled" })} onClose={() => undefined} />);
    expect(await screen.findByText("Will be recorded")).toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: "Cancel recording" }));
    expect(await screen.findByRole("button", { name: "Record" })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText("Will be recorded")).not.toBeInTheDocument());
    expect(requests.find((r) => r.method === "DELETE")?.path).toBe("/api/live/recordings/7?state=scheduled");
  });

  it("no longer says it will be recorded once its series is stopped", async () => {
    const user = userEvent.setup();
    let series = true;
    mockApi({
      "GET /api/live": () => summary,
      "GET /api/live/recordings": () => (series ? [makeRecording({ series: true })] : []),
      "GET /api/live/rules": () => (series ? [makeRecordingRule({ id: 3, scheduled: 1 })] : []),
      "DELETE /api/live/rules/3": () => {
        series = false;
        return undefined;
      },
    });
    renderWithProviders(<ProgramModal channel={channel} program={program({ recording: "scheduled", series_rule: true })} onClose={() => undefined} />);
    await user.click(await screen.findByRole("button", { name: "Stop series" }));
    // It asks: the series' options go with it.
    const question = screen.getByRole("dialog", { name: "Stop recording this series?" });
    expect(question).toHaveTextContent("its recordings to come are canceled");
    expect(series).toBe(true);
    await user.click(within(question).getByRole("button", { name: "Stop series" }));
    expect(await screen.findByRole("button", { name: "Record series" })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText("Will be recorded")).not.toBeInTheDocument());
  });
});
