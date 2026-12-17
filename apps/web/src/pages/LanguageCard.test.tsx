import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useTranslation } from "react-i18next";
import { afterEach, describe, expect, it } from "vitest";
import type { ServerStatus, User } from "@/api/types";
import { i18n, setDeviceLanguage, setLanguage } from "@/i18n";
import { setDateFormat, setTimeFormat } from "@/i18n/dates";
import { LanguagePicker } from "@/i18n/LanguagePicker";
import { LanguageSync } from "@/i18n/LanguageSync";
import { formatTimestamp } from "@/lib/format";
import { mockApi, renderWithProviders, testUser } from "@/test/render";
import { LanguageCard } from "./LanguageCard";

const server: ServerStatus = { name: "Den", version: "1.0.0", setup_required: false, language: "en" };

/** The browser in a language Pley doesn't have, so the server language counts. */
function browserIn(...tags: string[]) {
  Object.defineProperty(navigator, "languages", { value: tags, configurable: true });
}

afterEach(async () => {
  setDeviceLanguage(null);
  setDateFormat("auto");
  setTimeFormat("auto");
  delete (navigator as { languages?: unknown }).languages;
  await setLanguage("en");
});

describe("LanguageCard", () => {
  it("shows Pley in the language picked, and back in this device's with Automatic", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/server": () => server,
      "PATCH /api/me": (req) => ({ ...testUser, ...(req.body as Partial<User>) }),
    });
    const { client } = renderWithProviders(
      <>
        <LanguageSync />
        <LanguageCard />
      </>,
    );
    client.setQueryData(["me"], testUser);

    const picker = screen.getByLabelText("Language");
    expect(picker).toHaveValue("");
    expect(screen.getByRole("option", { name: "Automatic (English)" })).toBeInTheDocument();

    await user.selectOptions(picker, "Français");
    await waitFor(() => expect(requests.at(-1)?.body).toEqual({ language: "fr" }));
    // Every word, this card's own too, is French once the account has it.
    expect(await screen.findByText("Langue")).toBeInTheDocument();
    expect(i18n.language).toBe("fr");
    expect(document.documentElement.lang).toBe("fr");

    await user.selectOptions(screen.getByLabelText("Langue"), "");
    await waitFor(() => expect(requests.at(-1)?.body).toEqual({ language: null }));
    expect(await screen.findByText("Language")).toBeInTheDocument();
  });

  it("lists Turkish by its own name, and shows Pley in it", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/server": () => server,
      "PATCH /api/me": (req) => ({ ...testUser, ...(req.body as Partial<User>) }),
    });
    const { client } = renderWithProviders(
      <>
        <LanguageSync />
        <LanguageCard />
      </>,
    );
    client.setQueryData(["me"], testUser);

    await user.selectOptions(screen.getByLabelText("Language"), "Türkçe");
    await waitFor(() => expect(requests.at(-1)?.body).toEqual({ language: "tr" }));
    expect(await screen.findByText("Dil")).toBeInTheDocument();
    expect(document.documentElement.lang).toBe("tr");
  });

  it("lists Japanese by its own name after Chinese, and shows Pley in it", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/server": () => server,
      "PATCH /api/me": (req) => ({ ...testUser, ...(req.body as Partial<User>) }),
    });
    const { client } = renderWithProviders(
      <>
        <LanguageSync />
        <LanguageCard />
      </>,
    );
    client.setQueryData(["me"], testUser);

    const names = within(screen.getByLabelText("Language"))
      .getAllByRole("option")
      .map((option) => option.textContent);
    expect(names.slice(-4)).toEqual(["简体中文", "繁體中文", "日本語", "한국어"]);
    await user.selectOptions(screen.getByLabelText("Language"), "日本語");
    await waitFor(() => expect(requests.at(-1)?.body).toEqual({ language: "ja" }));
    expect(await screen.findByText("言語")).toBeInTheDocument();
    expect(document.documentElement.lang).toBe("ja");
  });

  it("lists Korean last, by its own name, and shows Pley in it", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/server": () => server,
      "PATCH /api/me": (req) => ({ ...testUser, ...(req.body as Partial<User>) }),
    });
    const { client } = renderWithProviders(
      <>
        <LanguageSync />
        <LanguageCard />
      </>,
    );
    client.setQueryData(["me"], testUser);

    const options = [...screen.getByLabelText<HTMLSelectElement>("Language").options].map((o) => o.textContent);
    expect(options.slice(-3)).toEqual(["繁體中文", "日本語", "한국어"]);
    await user.selectOptions(screen.getByLabelText("Language"), "한국어");
    await waitFor(() => expect(requests.at(-1)?.body).toEqual({ language: "ko" }));
    expect(await screen.findByText("언어")).toBeInTheDocument();
    expect(document.documentElement.lang).toBe("ko");
  });

  it("keeps the language of the last visit until the server has answered, where the browser's isn't Pley's", async () => {
    browserIn("it-IT");
    await setLanguage("fr");
    let answer: (status: ServerStatus) => void = () => {};
    mockApi({ "GET /api/server": () => new Promise<ServerStatus>((resolve) => (answer = resolve)) });
    renderWithProviders(<LanguageSync />);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(i18n.language).toBe("fr");
    // The server language once the server says it.
    answer({ ...server, language: "es" });
    await waitFor(() => expect(i18n.language).toBe("es"));
  });

  it("names the server language as Automatic where the browser's isn't Pley's", async () => {
    browserIn("it-IT");
    mockApi({ "GET /api/server": () => ({ ...server, language: "es" }) });
    renderWithProviders(<LanguageCard />);
    expect(await screen.findByRole("option", { name: "Automatic (Español)" })).toBeInTheDocument();
  });
});

describe("LanguageCard's date and time formats", () => {
  /** A page that writes a date and a time, as the pages do: with the language's words. */
  function Written() {
    useTranslation();
    return <p data-testid="written">{formatTimestamp(new Date(2026, 11, 5, 21, 5).getTime() / 1000)}</p>;
  }

  it("keeps them in this browser and shows them at once everywhere", async () => {
    const user = userEvent.setup();
    browserIn("en-US");
    const requests = mockApi({ "GET /api/server": () => server });
    renderWithProviders(
      <>
        <LanguageCard />
        <Written />
      </>,
    );
    expect(screen.getByTestId("written")).toHaveTextContent("Dec 5, 2026, 9:05 PM");
    // Automatic names what it writes here: an American browser's month first and 12 hours.
    expect(screen.getByLabelText("Date format")).toHaveValue("auto");
    expect(screen.getByLabelText("Date format").querySelector("option")?.textContent).toMatch(/^Automatic \([A-Z][a-z]{2} \d{1,2}, \d{4}\)$/);
    expect(screen.getByLabelText("Time format").querySelector("option")?.textContent).toMatch(/^Automatic \(\d{1,2}:\d{2} [AP]M\)$/);

    await user.selectOptions(screen.getByLabelText("Date format"), "dmy-dots");
    await user.selectOptions(screen.getByLabelText("Time format"), "24");
    expect(screen.getByTestId("written")).toHaveTextContent("05.12.2026, 21:05");
    expect(localStorage.getItem("pley.dateFormat")).toBe("dmy-dots");
    expect(localStorage.getItem("pley.timeFormat")).toBe("24");
    // Nothing is saved to the account.
    expect(requests.filter((r) => r.method !== "GET")).toEqual([]);
  });
});

describe("LanguagePicker", () => {
  it("picks this device's language before signing in, and Automatic goes back to the browser's", async () => {
    const user = userEvent.setup();
    mockApi({ "GET /api/server": () => ({ ...server, language: "fr" }) });
    renderWithProviders(
      <>
        <LanguageSync />
        <LanguagePicker />
      </>,
    );
    // The browser's language (English) before the server language.
    await user.click(await screen.findByRole("button", { name: "Choose a language" }));
    expect(screen.getByRole("menuitem", { name: "Automatic (English)" })).toBeInTheDocument();

    await user.click(screen.getByRole("menuitem", { name: "Español" }));
    await waitFor(() => expect(i18n.language).toBe("es"));
    expect(localStorage.getItem("pley.deviceLanguage")).toBe("es");

    await user.click(screen.getByRole("button", { name: "Elegir un idioma" }));
    await user.click(screen.getByRole("menuitem", { name: "Automático (English)" }));
    await waitFor(() => expect(i18n.language).toBe("en"));
    expect(localStorage.getItem("pley.deviceLanguage")).toBeNull();
  });
});
