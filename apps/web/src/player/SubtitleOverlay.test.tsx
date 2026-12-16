import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SubtitleOverlay } from "./SubtitleOverlay";
import { DEFAULT_SUBTITLE_STYLE, type SubtitleCue } from "./subtitles";

/** A cue as the browser's WebVTT parser gives it: `<i>` stays a tag, the rest is text. */
function cue(text: string, extra: Partial<SubtitleCue> = {}): SubtitleCue {
  return {
    startTime: 1,
    endTime: 2,
    text,
    line: "auto",
    snapToLines: true,
    getCueAsHTML: () => {
      const fragment = document.createDocumentFragment();
      const italic = /^<i>(.*)<\/i>$/.exec(text);
      if (italic) {
        const i = document.createElement("i");
        i.textContent = italic[1] ?? "";
        fragment.append(i);
      } else {
        fragment.append(text);
      }
      return fragment;
    },
    ...extra,
  };
}

/** The block cue `text` is drawn as, and what holds it: where it sits, and the style. */
const line = (text: string) => screen.getByText(text).closest(".subtitle-cue");
const place = () => screen.getByTestId("subtitles-bottom").style.paddingBottom;
const look = (name: string) => screen.getByTestId("subtitles-bottom").parentElement?.style.getPropertyValue(name);

describe("SubtitleOverlay", () => {
  it("draws nothing between lines", () => {
    render(<SubtitleOverlay cues={[]} lifted={false} style={DEFAULT_SUBTITLE_STYLE} />);
    expect(screen.queryByTestId("subtitles")).not.toBeInTheDocument();
  });

  it("draws the lines showing, with their italics, the file's markup never", () => {
    render(
      <SubtitleOverlay
        cues={[cue("Where are we?\nNo idea."), cue("<i>(thunder)</i>", { startTime: 2 }), cue("<img src=x onerror=alert(1)>")]}
        lifted={false}
        style={DEFAULT_SUBTITLE_STYLE}
      />,
    );
    const overlay = screen.getByTestId("subtitles");
    expect(overlay).toHaveTextContent("Where are we? No idea.");
    expect(overlay.querySelector("i")).toHaveTextContent("(thunder)");
    expect(overlay.querySelector("img")).toBeNull();
    expect(overlay).toHaveTextContent("<img src=x onerror=alert(1)>");
  });

  it("moves above the controls while they show, and has a box when asked", () => {
    const { rerender } = render(<SubtitleOverlay cues={[cue("Hi")]} lifted={false} style={DEFAULT_SUBTITLE_STYLE} />);
    expect(place()).toBe("6cqh");
    rerender(<SubtitleOverlay cues={[cue("Hi")]} lifted style={{ ...DEFAULT_SUBTITLE_STYLE, size: "large", background: "box" }} />);
    expect(place()).toBe("max(6cqh, 7rem)");
    expect(line("Hi")).toHaveAttribute("data-background", "box");
  });

  it("sits higher and in another font when asked", () => {
    const { rerender } = render(<SubtitleOverlay cues={[cue("Hi")]} lifted={false} style={{ ...DEFAULT_SUBTITLE_STYLE, position: "higher", font: "serif" }} />);
    expect(place()).toBe("16cqh");
    expect(look("--subtitle-font")).toContain("serif");
    rerender(<SubtitleOverlay cues={[cue("Hi")]} lifted style={{ ...DEFAULT_SUBTITLE_STYLE, position: "highest" }} />);
    expect(place()).toBe("max(22cqh, 7rem)");
  });

  it("dims the text alone to the brightness chosen", () => {
    const { rerender } = render(<SubtitleOverlay cues={[cue("Hi")]} lifted={false} style={DEFAULT_SUBTITLE_STYLE} />);
    expect(look("--subtitle-color")).toBe("#ffffff");
    rerender(<SubtitleOverlay cues={[cue("Hi")]} lifted={false} style={{ ...DEFAULT_SUBTITLE_STYLE, brightness: 70, background: "box" }} />);
    expect(look("--subtitle-color")).toBe("#b3b3b3");
    // The box stays as it is.
    expect(line("Hi")).toHaveAttribute("data-background", "box");
  });

  it("keeps a cue's lines together, for the box to follow each of them", () => {
    render(<SubtitleOverlay cues={[cue("Where are we?\nNo idea.")]} lifted={false} style={{ ...DEFAULT_SUBTITLE_STYLE, background: "box" }} />);
    const cues = document.querySelectorAll(".subtitle-cue");
    expect(cues).toHaveLength(1);
    expect(cues[0]?.children).toHaveLength(1);
    expect(cues[0]?.firstElementChild?.textContent).toBe("Where are we?\nNo idea.");
  });

  it("puts cues placed high at the top", () => {
    render(<SubtitleOverlay cues={[cue("SIGN", { line: 0 }), cue("Dialogue")]} lifted={false} style={DEFAULT_SUBTITLE_STYLE} />);
    const [top, bottom] = Array.from(screen.getByTestId("subtitles").firstElementChild?.children ?? []);
    expect(top).toHaveTextContent("SIGN");
    expect(bottom).toHaveTextContent("Dialogue");
  });
});
