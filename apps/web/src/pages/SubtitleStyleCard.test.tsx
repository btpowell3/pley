import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { SUBTITLE_STYLE_KEY } from "@/player/subtitles";
import { mockApi, renderWithProviders } from "@/test/render";
import { SubtitleStyleCard } from "./SubtitleStyleCard";

const stored = () => JSON.parse(localStorage.getItem(SUBTITLE_STYLE_KEY) ?? "null") as unknown;

describe("SubtitleStyleCard", () => {
  it("shows the style the player keeps, one kept before brightness at 100%", () => {
    localStorage.setItem(SUBTITLE_STYLE_KEY, JSON.stringify({ size: "huge", background: "box", font: "serif", position: "raised" }));
    renderWithProviders(<SubtitleStyleCard />);
    expect(screen.getByRole("radio", { name: "Huge" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "Dark box" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "Serif" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "Raised" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "100%" })).toBeChecked();
    expect(screen.getByRole("radiogroup", { name: "Brightness" })).toBeInTheDocument();
    expect(screen.getByTestId("subtitle-preview")).toHaveTextContent("Subtitles will look like this.");
  });

  it("keeps a choice where the player reads it, on this device alone", async () => {
    const requests = mockApi({});
    renderWithProviders(<SubtitleStyleCard />);
    await userEvent.click(screen.getByRole("radio", { name: "70%" }));
    expect(stored()).toEqual({ size: "normal", background: "none", font: "sans", position: "bottom", brightness: 70 });
    await userEvent.click(screen.getByRole("radio", { name: "Large" }));
    expect(stored()).toEqual({ size: "large", background: "none", font: "sans", position: "bottom", brightness: 70 });
    const line = screen.getByText("Subtitles will look like this.").closest(".subtitle-cue");
    expect(line?.parentElement?.style.getPropertyValue("--subtitle-color")).toBe("#b3b3b3");
    expect(requests).toHaveLength(0);
  });
});
