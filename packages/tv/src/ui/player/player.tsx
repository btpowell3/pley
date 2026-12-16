import { useComputed } from "@preact/signals";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { formatClock, formatTimeOfDay } from "../../format/format";
import { storedMemory } from "../../player/autoquality";
import { SEEK_MEMORY_KEY, storedSeekMemory } from "../../player/seekmemory";
import { initMusic } from "../../player/music";
import { serverNetwork } from "../../player/network";
import { COUNTDOWN_SECONDS, PlaybackController, type PlayerEnv, type SavedPlayback } from "../../player/controller";
import type { PlayRequest } from "../../player/plan";
import type { Marker, PlaybackMethod } from "../../api/types";
import { t } from "../../i18n";
import { skipShows } from "../../player/markers";
import { CountdownFill, thumbnailAt, sheetPath } from "../../player/nextup";
import { badgeText, MEDIA_STEP_MS, Seeker, STEP_MS } from "../../player/seeker";
import { speedLabel } from "../../player/speed";
import type { Key } from "../keys";
import { useUi } from "../context";
import { Pill, TextButton } from "../kit/buttons";
import { F, G } from "../kit/focusable";
import { Icon, type IconName } from "../kit/icons";
import { Toast } from "../kit/toast";
import { sentence, useApp } from "../screens/common";
import { chapterName, CompactReadout, PlayerPanels, subtitlesOffered, type PlayerPanel } from "./panels";
import { PictureSubtitles, TextSubtitles } from "./subtitles";

/** Controls hide this long after the last key while a video plays. */
const HIDE_MS = 5_000;
/** The buffering ring shows after this long. */
const RING_MS = 500;
/** The same while it moves to a stream made ready beside the last one (`switching`): that takes moments, and shows no ring. */
const SWITCH_RING_MS = 2_500;
/** The player leaves this long after the server stopped it. */
const STOPPED_LEAVE_MS = 20_000;
/** A track picked with a media key, and what the user's remote on another device did, is said this long. */
const BRIEF_MS = 2_000;

const MEDIA_KEYS: Key[] = ["playPause", "play", "pause", "stop", "fastForward", "rewind", "next", "previous", "captions", "audio"];

/** The scrubber's line, in canvas px. */
const BAR_LEFT = 48;
const BAR_WIDTH = 864;

/**
 * The player (TvPlayerScreen): the TV's own player under the page, the
 * subtitles drawn above it, the controls and their panels, Skip, Up Next,
 * and the remote's keys as the Android TV app reads them.
 */
export function PlayerScreen(p: { request: PlayRequest; pressedAt: number }) {
  const app = useApp();
  const ui = useUi();
  const host = useRef<HTMLDivElement>(null);
  const probe = useRef<string[] | null>(null);
  const [saved, setSaved] = useState<SavedPlayback | null>(null);
  const [run, setRun] = useState(0);

  // One controller per run: a new one when the TV shows the app again after hiding it.
  const controller = useMemo(() => {
    const request = saved ? saved.request : p.request;
    const env: PlayerEnv = {
      api: ui.api,
      reporter: app.reporter,
      engine: () => app.platform.createEngine(host.current!, { player: () => app.settings.value.player }),
      caps: () =>
        app.caps().then((r) => {
          probe.current = r?.dvContainers ?? null;
          return r ? r.caps : null;
        }),
      keyedUrls: true,
      dvContainers: () => probe.current,
      clientId: app.installId(),
      offsets: app.offsets,
      quality: { remembered: () => saved?.quality ?? app.settings.value.quality, remember: (id) => app.updateSettings({ quality: id }) },
      autoMemory: storedMemory(app.store, `pley.autoQuality.${ui.api.server}`),
      network: serverNetwork(ui.api, app.installId()),
      seekMemory: storedSeekMemory(app.store, SEEK_MEMORY_KEY),
      autoplayNext: () => app.settings.value.autoplayNext,
      events: (l) => app.onEvent(l),
      cachedItem: (id) => app.cachedItem(id),
    };
    return new PlaybackController(request, env, saved ? undefined : p.pressedAt);
  }, [run]);

  useLayoutEffect(() => {
    initMusic(app).yieldToVideo();
    document.documentElement.classList.add("playing");
    controller.start();
    if (saved && !saved.playing) setTimeout(() => controller.pause(), 0);
    return () => {
      controller.close();
      document.documentElement.classList.remove("playing");
    };
  }, [controller]);

  // While it plays, Home and the pages wait to ask the server again; after it, they do (its reports moved resume points).
  useLayoutEffect(() => {
    app.holdRefresh(true);
    return () => app.holdRefresh(false);
  }, []);

  // The TV hides the app (Home, another app): the playback ends, to start again where it was.
  useEffect(() => {
    let away: SavedPlayback | null = null;
    const off = app.visible.subscribe((visible) => {
      if (!visible && !away) {
        away = controller.saveState();
        controller.close();
      } else if (visible && away) {
        setSaved(away);
        away = null;
        setRun((n) => n + 1);
      }
    });
    return off;
  }, [controller]);

  return <PlayerView key={run} controller={controller} host={host} queued={!!(saved ? saved.request : p.request).queue} />;
}

/** The screen of one run of the player: what `controller` plays, its controls and its notices. */
export function PlayerView(p: { controller: PlaybackController; host: { current: HTMLDivElement | null }; queued: boolean }) {
  const app = useApp();
  const ui = useUi();
  const c = p.controller;
  const s = c.state.value;
  // The clock ticks twice a second: what follows it (the times, the scrubber) reads it itself, so the rest isn't drawn again.
  const clockNow = () => c.clock.peek();
  // Only the setting this screen draws by: the subtitles' look changes (each step in the Style panel) redraw them alone.
  const playbackDetails = useComputed(() => app.settings.value.playbackDetails).value;
  const [controls, setControls] = useState(false);
  const [panel, setPanel] = useState<PlayerPanel | null>(null);
  const [toast, setToast] = useState<{ text: string; ms: number; n: number; error: boolean } | null>(null);
  const [, setSeekTick] = useState(0);
  const [ring, setRing] = useState(false);
  const lastInput = useRef(Date.now());
  const rememberedSubtitle = useRef<number | null>(null);
  const seeker = useMemo(
    () =>
      new Seeker({
        onSeek: (ms) => c.seekTo(ms),
        onChange: () => setSeekTick((n) => n + 1),
      }),
    [c],
  );
  const playing = s.phase.kind === "playing" || s.phase.kind === "buffering" || s.phase.kind === "preparing";
  const error = s.phase.kind === "error" ? s.phase : null;

  const leave = () => {
    c.close();
    ui.nav.pop();
  };
  const say = (text: string, ms = 3500, error = false) => setToast({ text, ms, n: Date.now(), error });

  // What the player did about the quality, and where to change it (6 s, as an error's toast).
  useEffect(() => {
    if (s.canPlayOriginal && s.note) say(t("player.toasts.playOriginalInQuality", { note: s.note }), 6_000);
  }, [s.canPlayOriginal]);
  useEffect(() => {
    if (s.suggestLowerQuality && s.note) say(t("player.toasts.chooseInQuality", { note: s.note }), 6_000, true);
  }, [s.suggestLowerQuality]);

  // The TV keeps the screen on while a video plays.
  useEffect(() => {
    app.platform.keepAwake(playing);
  }, [playing]);
  useEffect(() => () => app.platform.keepAwake(false), []);

  // Time to the first frame, for measuring against the Android TV app.
  useEffect(() => {
    if (s.firstFrameMs !== null) console.info(`pley: first frame ${s.firstFrameMs} ms after the press`);
  }, [s.firstFrameMs]);

  // The controller's one-shot notices become toasts.
  useEffect(() => {
    if (!s.notice) return;
    say(s.notice);
    c.dismissNotice();
  }, [s.notice]);
  // What the user's remote, on another device, did: said for a moment, the controls left as they are, since whoever pressed it isn't here.
  // Keyed by its count: the same words again are said again.
  useEffect(() => {
    if (!s.remoteNotice) return;
    say(s.remoteNotice, BRIEF_MS);
    c.dismissRemoteNotice();
  }, [s.remoteNoticeId]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), toast.ms);
    return () => clearTimeout(t);
  }, [toast?.n]);

  // The ring after half a second of preparing or buffering; 2.5 s for a switch to a stream made ready.
  const waiting = s.phase.kind === "preparing" || s.phase.kind === "buffering";
  useEffect(() => {
    if (!waiting) {
      setRing(false);
      return;
    }
    const t = setTimeout(() => setRing(true), s.switching ? SWITCH_RING_MS : RING_MS);
    return () => clearTimeout(t);
  }, [waiting]);

  // The end with nothing next, a server stop after 20 s: the player leaves.
  useEffect(() => {
    if (s.phase.kind === "ended") leave();
  }, [s.phase.kind]);
  useEffect(() => {
    if (!s.stoppedByServer) return;
    const t = setTimeout(leave, STOPPED_LEAVE_MS);
    return () => clearTimeout(t);
  }, [s.stoppedByServer]);

  // Up Next or an error takes over: the pending seek goes, the panel and controls close.
  useEffect(() => {
    if (!s.upNext && !error) return;
    seeker.cancel();
    setPanel(null);
    setControls(false);
  }, [!!s.upNext, !!error]);

  // When the user's remote last paused it: a key here since makes the pause the person's.
  const remotePausedAt = useRef(0);
  useEffect(() => {
    if (s.pausedByRemote) remotePausedAt.current = Date.now();
  }, [s.pausedByRemote]);

  // Controls hide 5 s after the last key while a video plays. A pause keeps them up; the remote's only once a key here makes it the person's.
  useEffect(() => {
    if (!controls || panel || !(playing || s.pausedByRemote) || seeker.target !== null) return;
    const t = setInterval(() => {
      const pausedHere = !playing && lastInput.current > remotePausedAt.current;
      if (!pausedHere && Date.now() - lastInput.current >= HIDE_MS) setControls(false);
    }, 250);
    return () => clearInterval(t);
  }, [controls, panel, playing, seeker.target, s.pausedByRemote]);

  /** Focuses `fid` once it is drawn, or `instead` when it isn't there. */
  const focusFid = (fid: string, instead?: string) =>
    setTimeout(() => {
      const find = (id: string) => document.querySelector<HTMLElement>(`.player [data-fid="${id}"]`);
      const el = find(fid) ?? (instead ? find(instead) : null);
      if (el) ui.focus.focus(el);
    }, 0);
  const show = (focus: string) => {
    setControls(true);
    focusFid(focus);
  };
  // A controller still meaning to play while it says paused shows Play: pressing it plays, not pauses.
  const playPause = () => {
    if (c.wantsToPlay && !c.waitsToPlay) {
      c.pause();
      if (!controls) show("scrubber");
    } else c.play();
  };
  // Skip: on its own for its first 8 s in a marker, then only with the controls (where Up from the scrubber reaches it).
  const skipFree = !s.upNext && !error && !(controls && seeker.target !== null);
  const skipShown = skipFree && skipShows(!!s.skipLabel, s.skipAlone, controls);
  const skipAlone = skipFree && skipShows(!!s.skipLabel, s.skipAlone, false);

  // Without subtitles too, where the server can search for some.
  const subtitlesShown = s.itemId > 0 && subtitlesOffered(s);

  // A new Skip takes focus while nothing else is up; the hidden-controls focus holder otherwise, as Skip goes after its 8 s.
  // With the controls up, a button that goes while it has focus leaves it to the scrubber: Skip (pressed, its marker over),
  // Subtitles (nothing left to choose there).
  useEffect(() => {
    if (panel || s.upNext || error) return;
    if (controls) {
      const had = ui.focus.current;
      if (had && !had.isConnected) focusFid("scrubber");
      return;
    }
    if (skipShown) focusFid("skip");
    else focusFid("video");
  }, [skipShown, subtitlesShown, controls, !!panel, !!s.upNext, !!error]);
  useEffect(() => {
    if (s.upNext) focusFid("playnow");
  }, [s.upNext?.itemId]);
  useEffect(() => {
    if (error) focusFid(error.canRetry ? "retry" : "back");
  }, [!!error]);

  const chapters = s.chapters;
  // Next plays the next episode, or a playlist's or a collection's next title, as on the web; else the next chapter.
  const nextTitle = s.subtitle !== null || p.queued;
  const hasPrevNext = nextTitle || chapters.length > 1;

  const media = (key: Key) => {
    const { positionMs: position, durationMs: duration } = clockNow();
    switch (key) {
      case "playPause":
        playPause();
        return;
      case "play":
        c.play();
        return;
      case "pause":
        c.pause();
        if (!controls && !s.upNext && !error) show("scrubber");
        return;
      case "stop":
        leave();
        return;
      case "fastForward":
        seeker.press(1, MEDIA_STEP_MS, position, duration);
        return;
      case "rewind":
        seeker.press(-1, MEDIA_STEP_MS, position, duration);
        return;
      case "next": {
        if (nextTitle) {
          c.playNext();
          return;
        }
        const from = seeker.target ?? position;
        const next = chapters.filter((ch) => ch.startMs > from + 1000)[0];
        if (next) c.seekTo(next.startMs);
        return;
      }
      case "previous": {
        const from = seeker.target ?? position;
        const at = chapters.reduce((found, ch, i) => (ch.startMs <= from ? i : found), -1);
        if (at < 0) c.seekTo(0);
        else if (from - chapters[at]!.startMs > 3000 || at === 0) c.seekTo(chapters[at]!.startMs);
        else c.seekTo(chapters[at - 1]!.startMs);
        return;
      }
      case "captions": {
        const on = s.subtitles.filter((t) => t.selected && t.index !== null)[0];
        if (on) {
          rememberedSubtitle.current = on.index;
          c.selectSubtitle(null);
          say(t("player.toasts.subtitlesOff"), BRIEF_MS);
        } else {
          const tracks = s.subtitles.filter((t) => t.index !== null);
          const pick = tracks.filter((t) => t.index === rememberedSubtitle.current)[0] ?? tracks.filter((t) => !t.burnIn)[0] ?? tracks[0];
          if (pick) {
            c.selectSubtitle(pick.index);
            say(t("player.toasts.subtitles", { track: pick.label }), BRIEF_MS);
          }
        }
        return;
      }
      case "audio": {
        const tracks = s.audio;
        if (tracks.length < 2) return;
        const at = tracks.findIndex((t) => t.selected);
        const next = tracks[(at + 1) % tracks.length]!;
        if (next.index !== null) c.selectAudio(next.index);
        say(t("player.toasts.audio", { track: next.label }), BRIEF_MS);
        return;
      }
      default:
        return;
    }
  };

  // The remote, in the Android app's order: media keys, an error, Up Next, a panel, then the controls.
  useEffect(
    () =>
      ui.input.push((key, e) => {
        lastInput.current = Date.now();
        if (MEDIA_KEYS.indexOf(key) >= 0) {
          if (e.type === "down" && !e.repeat) mediaRef.current(key);
          return true;
        }
        const st = c.state.value;
        if (st.phase.kind === "error") {
          if (key === "back") {
            if (e.type === "down") leave();
            return true;
          }
          return false;
        }
        if (st.upNext) {
          if (key === "up" || key === "down") return true;
          if (key === "back") {
            if (e.type === "down") c.cancelUpNext();
            return true;
          }
          return false;
        }
        if (panelRef.current) return false;
        const busy = st.phase.kind === "preparing";
        const focused = ui.focus.current?.getAttribute("data-fid") ?? null;
        if (!controlsRef.current) {
          if (key === "ok") {
            if (focused === "skip") return false;
            if (e.type === "down" && !e.repeat && !busy) playPauseRef.current();
            return true;
          }
          if (key === "left" || key === "right") {
            if (busy) return true;
            if (e.type === "up") {
              if (seeker.holding) seeker.release();
              return true;
            }
            const dir = key === "right" ? 1 : -1;
            if (e.repeat) {
              if (!seeker.holding) show("scrubber");
              seeker.repeat(dir, c.clock.value.positionMs, c.clock.value.durationMs);
            } else seeker.press(dir, STEP_MS, c.clock.value.positionMs, c.clock.value.durationMs);
            return true;
          }
          if (e.type !== "down") return key === "up" || key === "down" || key === "back" || key === "menu" || key === "info";
          if (key === "up") {
            show("scrubber");
            return true;
          }
          if (key === "down") {
            show(st.subtitles.length ? "subtitles" : "info");
            return true;
          }
          if (key === "menu" || key === "info") {
            show(skipAloneRef.current ? "skip" : "scrubber");
            return true;
          }
          if (key === "back") {
            leave();
            return true;
          }
          return false;
        }
        // Controls shown.
        if (key === "back") {
          if (e.type === "down") {
            setControls(false);
            focusFid(skipAloneRef.current ? "skip" : "video");
          }
          return true;
        }
        if (focused === "scrubber") {
          if (key === "left" || key === "right") {
            if (busy) return true;
            if (e.type === "up") {
              if (seeker.holding) seeker.release();
              return true;
            }
            const dir = key === "right" ? 1 : -1;
            if (e.repeat) seeker.repeat(dir, c.clock.value.positionMs, c.clock.value.durationMs);
            else seeker.press(dir, STEP_MS, c.clock.value.positionMs, c.clock.value.durationMs);
            return true;
          }
          if (key === "ok") {
            if (e.type === "down" && !e.repeat && !busy) playPauseRef.current();
            return true;
          }
          if (key === "down") {
            if (e.type === "down") focusFid("playpause");
            return true;
          }
          if (key === "up") {
            if (e.type === "down" && skipShownRef.current) focusFid("skip");
            return true;
          }
        }
        return false;
      }),
    [c],
  );
  // The pointer (the Magic Remote, a mouse) moving shows the controls and keeps them up, as a key does.
  useEffect(() => {
    const moved = () => {
      if (!ui.input.pointerMoved) return;
      lastInput.current = Date.now();
      const st = c.state.value;
      if (!controlsRef.current && !panelRef.current && !st.upNext && st.phase.kind !== "error") show("scrubber");
    };
    document.addEventListener("mousemove", moved);
    return () => document.removeEventListener("mousemove", moved);
  }, [c]);
  // The handler above is pushed once: it reaches this render's media keys and state through these.
  const mediaRef = useRef(media);
  mediaRef.current = media;
  const playPauseRef = useRef(playPause);
  playPauseRef.current = playPause;
  const controlsRef = useRef(controls);
  controlsRef.current = controls;
  const panelRef = useRef(panel);
  panelRef.current = panel;
  const skipShownRef = useRef(skipShown);
  skipShownRef.current = skipShown;
  const skipAloneRef = useRef(skipAlone);
  skipAloneRef.current = skipAlone;

  // The panel before this one, while one opens another (Subtitles' Style, and back): where focus goes back to.
  const panelFrom = useRef<PlayerPanel | null>(null);
  const openPanel = (which: PlayerPanel) => {
    panelFrom.current = panel;
    setPanel(which);
  };
  const closePanel = () => {
    const opener = panel;
    panelFrom.current = null;
    setPanel(null);
    // Subtitles' button can have gone meanwhile: a search told the server can't, on a title without any.
    if (opener) focusFid(opener === "find" || opener === "style" ? "subtitles" : opener, "scrubber");
  };

  // Its panel closes with it: nothing would be left there to choose.
  useEffect(() => {
    if (panel === "subtitles" && !subtitlesShown) closePanel();
  }, [panel, subtitlesShown]);

  const target = seeker.target;
  const engineStats = () => c.engine?.stats() ?? null;
  const readoutShown = playbackDetails && !controls && !panel && !s.upNext && !error;
  return (
    <div class="player">
      <div
        ref={(el) => {
          p.host.current = el;
        }}
        class="engine-host"
      />
      {/* Under the subtitles, so they stay clear over it. */}
      <div class={`player-scrim${controls ? " in" : ""}`} />
      <PlayerSubtitles controller={c} lifted={controls} />
      <F class="video-holder" fid="video" disabled={controls} label={t("player.controls.video")} />
      <div class={`player-controls${controls ? " in" : ""}`} aria-hidden={!controls}>
        <div class="player-top">
          <div style="min-width:0;flex:1;padding-right:300px">
            <div class="t-title c-fg one-line">{s.title}</div>
            {s.subtitle && <div class="t-label c-muted one-line" style="margin-top:4px">{s.subtitle}</div>}
          </div>
          <div class="player-clock">
            <div class="player-clock-row">
              {s.method && <MethodBadge method={s.methodKind} text={s.method} />}
              <TimeOfDay hours24={app.clock24()} />
            </div>
          </div>
        </div>
        {target !== null && controls && <SeekPreview state={s} targetMs={target} durationMs={clockNow().durationMs} />}
        <PlayerTimes controller={c} live={controls && s.phase.kind === "playing"} />
        <Scrubber controller={c} targetMs={target} markers={s.markers} chapters={chapters.map((ch) => ch.startMs)} />
        <G kind="row" class="player-row">
          <div class="row-left">
            {chapters.length > 1 && <PlayerButton fid="chapters" icon="list-video" label={t("player.controls.chapters")} onSelect={() => openPanel("chapters")} />}
            {s.speeds.length > 0 && (
              <PlayerButton
                fid="speed"
                icon="fast-forward"
                label={s.speed === 1 ? t("player.controls.speed") : t("player.controls.speedAt", { speed: speedLabel(s.speed) })}
                onSelect={() => openPanel("speed")}
              />
            )}
          </div>
          <div class="row-centre">
            {hasPrevNext && <PlayerButton fid="previous" icon="skip-back" iconSize={24} label={t("player.controls.previous")} bare onSelect={() => media("previous")} />}
            <PlayerButton fid="playpause" icon={playing ? "pause" : "play"} label={playing ? t("player.controls.pause") : t("common.actions.play")} big bare onSelect={playPause} />
            {hasPrevNext && <PlayerButton fid="next" icon="skip-forward" iconSize={24} label={t("player.controls.next")} bare onSelect={() => media("next")} />}
          </div>
          <div class="row-right">
            {subtitlesShown && <PlayerButton fid="subtitles" icon="captions" label={t("player.controls.subtitles")} onSelect={() => openPanel("subtitles")} />}
            {s.audio.length > 1 && <PlayerButton fid="audio" icon="audio-lines" label={t("player.controls.audio")} onSelect={() => openPanel("audio")} />}
            {s.qualities.length > 0 && <PlayerButton fid="quality" icon="gauge" label={t("player.controls.quality")} onSelect={() => openPanel("quality")} />}
            <PlayerButton fid="info" icon="info" label={t("player.controls.info")} onSelect={() => openPanel("info")} />
          </div>
        </G>
      </div>
      {readoutShown && <CompactReadout state={s} controller={c} stats={engineStats} />}
      {skipShown && (
        <G kind="row" class={`skip-box${controls ? " lifted" : ""}`}>
          <F class="skip-pill t-caption" fid="skip" label={s.skipLabel!} onSelect={() => c.skip()}>
            <span>{s.skipLabel}</span>
            <span style="margin-left:8px;display:flex"><Icon name="chevrons-right" size={18} /></span>
          </F>
        </G>
      )}
      {s.upNext && <UpNextCard card={s.upNext} reduced={ui.reducedMotion} onPlay={() => c.playNext()} onCancel={() => c.cancelUpNext()} />}
      {!controls && seeker.badgeMs !== 0 && (
        <div class="seek-badge t-label" style={`left:${seeker.badgeMs < 0 ? 149.3 : 746.7}px`}>
          {badgeText(seeker.badgeMs)}
        </div>
      )}
      {ring && !error && (
        <div class="player-ring" role="status" aria-label={t("common.states.loading")}>
          <div />
        </div>
      )}
      {ring && !error && s.reconnecting && (
        <div class="player-reconnecting t-label c-fg" role="status" aria-live="polite">
          {t("player.errors.reconnecting")}
        </div>
      )}
      {panel && (
        <PlayerPanels
          panel={panel}
          from={panelFrom.current}
          state={s}
          controller={c}
          positionMs={clockNow().positionMs}
          onClose={closePanel}
          onOpen={openPanel}
          stats={engineStats}
          engineName={c.engine?.name ?? ""}
        />
      )}
      {error && (
        <div class="player-error">
          <div class="t-page c-fg" style="text-align:center">
            {s.stoppedByServer ? t("player.errors.stopped") : error.title ?? t("player.errors.cantPlay")}
          </div>
          <div class="t-body c-muted lines-4" style="margin-top:12px;text-align:center;white-space:pre-line">
            {sentence(error.message)}
          </div>
          <G kind="row" class="buttons" style="margin-top:32px;justify-content:center">
            {error.canRetry ? (
              <>
                <Pill label={t("common.actions.tryAgain")} icon="refresh-cw" fid="retry" onSelect={() => c.retry()} />
                <TextButton label={t("common.actions.back")} fid="back" onSelect={leave} />
              </>
            ) : (
              <Pill label={t("common.actions.back")} icon="arrow-left" fid="back" onSelect={leave} />
            )}
          </G>
        </div>
      )}
      <Toast toast={toast ? { text: toast.text, error: toast.error, id: toast.n } : null} low={controls} />
    </div>
  );
}

/**
 * A button of the control row (the Android TV app's PlayerRoundButton): 36 px
 * with a 20 px glyph (Play/Pause 44 and 26; the transport's 24), the glyph
 * alone until focused, its label 8 under it while focused. `bare`, the label
 * is only heard: a star says it all, and so do Previous, Play/Pause and Next.
 */
export function PlayerButton(p: { fid: string; icon: IconName; label: string; big?: boolean; bare?: boolean; iconSize?: number; onSelect: () => void }) {
  return (
    <div class={`pbtn-box${p.big ? " big" : ""}`}>
      <F class={`pbtn${p.big ? " big" : ""}`} fid={p.fid} label={p.label} onSelect={p.onSelect}>
        <Icon name={p.icon} size={p.big ? 26 : p.iconSize ?? 20} />
      </F>
      {!p.bare && (
        <div class="pbtn-label t-caption" aria-hidden="true">
          {p.label}
        </div>
      )}
    </div>
  );
}

/** The badge's color for how it plays: a file as it is, a direct stream, or a transcode. */
function methodClass(method: PlaybackMethod | null): string {
  if (method === "direct") return "direct";
  if (method === "remux") return "stream";
  return "transcode";
}

/** How it plays, in its words and its color: over a title, and over a live channel. */
export function MethodBadge(p: { method: PlaybackMethod | null; text: string }) {
  return <span class={`method-badge t-caption ${methodClass(p.method)}`}>{p.text}</span>;
}

/**
 * The elapsed and remaining time over the scrubber. While the controls
 * show a playing video they change on each whole second of it, as Media3's
 * controls do: the engine is asked where it is then, between the clock's
 * ticks, so no second shows for half a second or for one and a half.
 */
function PlayerTimes(p: { controller: PlaybackController; live: boolean }) {
  const clock = p.controller.clock.value;
  const [, setBeat] = useState(0);
  const position = p.live ? p.controller.livePositionMs() : clock.positionMs;
  useEffect(() => {
    if (!p.live) return;
    // Just past the next whole second; at least 200 ms on (Media3's least).
    const t = setTimeout(() => setBeat((n) => n + 1), Math.max(200, 1005 - (position % 1000)));
    return () => clearTimeout(t);
  });
  return (
    <div class="player-times t-caption c-fg">
      <span>{formatClock(position)}</span>
      <span>{`−${formatClock(Math.max(0, clock.durationMs - position))}`}</span>
    </div>
  );
}

/** The time of day, as the clock on the wall has it: drawn again on the minute. */
export function TimeOfDay(p: { hours24: boolean }) {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const t = setTimeout(() => setNow(new Date()), 60_000 - (Date.now() % 60_000) + 50);
    return () => clearTimeout(t);
  }, [now]);
  return <span class="t-label c-muted">{formatTimeOfDay(now, p.hours24)}</span>;
}

/** The scrubber: played, buffered, chapter gaps, the thumb at the seek target (else where it plays), the marker's name under it. */
function Scrubber(p: { controller: PlaybackController; targetMs: number | null; markers: Marker[]; chapters: number[] }) {
  const clock = p.controller.clock.value;
  const d = clock.durationMs;
  const thumbMs = p.targetMs ?? clock.positionMs;
  const frac = (ms: number) => (d > 0 ? Math.max(0, Math.min(1, ms / d)) : 0);
  const marker = p.markers.filter((m) => thumbMs >= m.start_ms && thumbMs < m.end_ms)[0];
  const markerX = marker ? Math.max(BAR_LEFT, Math.min(BAR_LEFT + BAR_WIDTH, BAR_LEFT + BAR_WIDTH * frac((marker.start_ms + marker.end_ms) / 2))) : 0;
  // The pointer's click seeks to where it is on the bar: the screen's pixels back to the canvas's, which
  // the bar is laid out in (an element's own rectangle comes in either, by the engine's age).
  const ui = useUi();
  const seekAt = (at: { clientX: number }) => {
    if (d <= 0) return;
    p.controller.seekTo(Math.round(d * Math.max(0, Math.min(1, (at.clientX / ui.scale - BAR_LEFT) / BAR_WIDTH))));
  };
  return (
    <>
      <F class="scrubber" fid="scrubber" label={t("player.controls.seekValue", { time: formatClock(clock.positionMs), duration: formatClock(d) })} onClick={seekAt}>
        <div class="bar">
          <div class="bar-buffered" style={`width:${frac(clock.bufferedMs) * 100}%`} />
          <div class="bar-played" style={`width:${frac(clock.positionMs) * 100}%`} />
          {p.chapters
            .filter((ms) => ms > 0 && frac(ms) * BAR_WIDTH > 2 && frac(ms) * BAR_WIDTH < BAR_WIDTH - 2)
            .map((ms) => (
              <div key={ms} class="bar-gap" style={`left:${frac(ms) * 100}%`} />
            ))}
        </div>
        {/* Kept a radius in from either end, as the Android app draws it. */}
        <div class="thumb" style={`left:${Math.max(6, Math.min(BAR_WIDTH - 6, frac(thumbMs) * BAR_WIDTH))}px`} />
      </F>
      {marker && (
        <div class="marker-label t-caption c-muted" style={`left:${markerX}px`}>
          {marker.kind === "intro" ? t("player.controls.intro") : t("player.controls.credits")}
        </div>
      )}
    </>
  );
}

/** The picture at the seek target: a seek preview, else the chapter's picture; its time and chapter under it. */
function SeekPreview(p: { state: ReturnType<PlaybackController["state"]["peek"]>; targetMs: number; durationMs: number }) {
  const ui = useUi();
  const tp = p.state.trickplay;
  const bucket = Math.floor(p.targetMs / 2000) * 2000;
  const tile = tp && tp.info.count > 0 ? thumbnailAt(tp.info, bucket) : null;
  const [sheetUrl, setSheetUrl] = useState<string | null>(null);
  const sheet = tile && tp ? ui.api.url(sheetPath(tp.fileId, tp.info, tile.sheet)) : null;
  useEffect(() => {
    if (!sheet) return;
    return ui.images.load(sheet, (u) => setSheetUrl(u), -1);
  }, [sheet]);
  const chapters = p.state.chapters;
  const at = chapters.reduce((found, ch, i) => (ch.startMs <= p.targetMs ? i : found), -1);
  const chapter = at >= 0 ? chapters[at]! : null;
  const chapterImage = !tile && chapter?.imageUrl ? chapter.imageUrl : null;
  const x = Math.max(BAR_LEFT, Math.min(BAR_LEFT + BAR_WIDTH, BAR_LEFT + (p.durationMs > 0 ? (BAR_WIDTH * p.targetMs) / p.durationMs : 0)));
  const picture = (tile && sheetUrl) || chapterImage;
  const scale = tp ? 240 / tp.info.width : 1;
  return (
    <div class="seek-preview" style={`left:${Math.max(48 + 120, Math.min(912 - 120, x)) - 120}px;top:${picture ? 212 : 353}px`}>
      {tile && sheetUrl && tp ? (
        <div class="preview-box">
          <div
            style={`width:${tp.info.width}px;height:${tp.info.height}px;transform-origin:0 0;transform:scale(${scale});background-image:url("${sheetUrl}");background-position:${-tile.x}px ${-tile.y}px;background-repeat:no-repeat`}
          />
        </div>
      ) : chapterImage ? (
        <div class="preview-box">
          <ChapterImage path={chapterImage} />
        </div>
      ) : null}
      <div class="t-label c-fg" style="margin-top:6px;text-align:center">
        {formatClock(p.targetMs)}
      </div>
      {chapter && (
        <div class="t-caption c-muted one-line" style="text-align:center">
          {chapterName(chapter.title, at + 1)}
        </div>
      )}
    </div>
  );
}

function ChapterImage(p: { path: string }) {
  const ui = useUi();
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => ui.images.load(ui.images.url(p.path, 240 * ui.scale), (u) => setSrc(u), -1), [p.path]);
  return src ? <img src={src} alt="" style="width:100%;height:100%;object-fit:cover" /> : null;
}

/**
 * Up Next (TvUpNextCard): the next one's title, Play now with the countdown
 * in it, Cancel. No still: the card stays small over the credits.
 */
function UpNextCard(p: { card: NonNullable<ReturnType<PlaybackController["state"]["peek"]>["upNext"]>; reduced: boolean; onPlay: () => void; onCancel: () => void }) {
  return (
    <div class="upnext-card">
      <div style="padding:16px">
        {/* Announced once, as the card shows: not Play now's seconds, every one of them. */}
        <div role="status" aria-live="polite">
          <div class="t-caption c-muted one-line">{p.card.heading}</div>
          <div class="t-title c-fg lines-2">{p.card.title}</div>
        </div>
        <G kind="row" class="upnext-buttons">
          <PlayNowButton left={p.card.secondsLeft} reduced={p.reduced} onPlay={p.onPlay} />
          <TextButton label={t("common.actions.cancel")} variant="tall" onSelect={p.onCancel} />
        </G>
      </div>
    </div>
  );
}

/**
 * "Play now", with the countdown in it (the Android app's PlayNowButton):
 * "Play now (7)" and a sweep across the button, moving smoothly ("Next in 7"
 * and a step each second with reduced motion). The sweep is drawn again each
 * frame while it moves, straight into its style, so nothing renders again
 * ([CountdownFill]). The button keeps the width of the countdown's first
 * second as the count shortens: those words, unseen, hold the label's room.
 */
function PlayNowButton(p: { left: number | null; reduced: boolean; onPlay: () => void }) {
  const sweep = useRef<HTMLDivElement>(null);
  const fill = useMemo(() => new CountdownFill(COUNTDOWN_SECONDS), []);
  useEffect(() => {
    const el = sweep.current;
    if (!el) return;
    if (p.left === null) fill.reset();
    else fill.set(p.left, performance.now(), !p.reduced);
    let frame = 0;
    const draw = () => {
      const now = performance.now();
      el.style.transform = `scaleX(${fill.at(now).toFixed(4)})`;
      if (fill.moving(now)) frame = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(frame);
  }, [p.left, p.reduced]);
  return (
    <F class="playnow t-label" fid="playnow" label={t("player.upNext.playNow")} onSelect={p.onPlay}>
      <div ref={sweep} class="playnow-sweep" aria-hidden="true" />
      <Icon name="play" size={22} />
      <span class="playnow-label">
        <span class="playnow-widest" aria-hidden="true">
          {playNowLabel(p.left === null ? null : COUNTDOWN_SECONDS, p.reduced)}
        </span>
        <span class="playnow-words">{playNowLabel(p.left, p.reduced)}</span>
      </span>
    </F>
  );
}

/** Play now's words: with the seconds left while a countdown runs. */
function playNowLabel(left: number | null, reduced: boolean): string {
  if (left === null) return t("player.upNext.playNow");
  return t(reduced ? "player.upNext.nextIn" : "player.upNext.playNowIn", { seconds: left });
}

/**
 * What the controller shows of the subtitles, in the look Settings and the
 * Style panel keep: drawn on their own, so a new line or a changed look
 * redraws only them.
 */
function PlayerSubtitles(p: { controller: PlaybackController; lifted: boolean }) {
  const settings = useApp().settings.value;
  const shown = p.controller.subs.value;
  return (
    <>
      {shown.picture && <PictureSubtitles frame={shown.picture} />}
      {shown.cues.length > 0 && (
        <TextSubtitles
          cues={shown.cues}
          size={settings.subtitleSize}
          box={settings.subtitleBox}
          font={settings.subtitleFont}
          position={settings.subtitlePosition}
          brightness={settings.subtitleBrightness}
          lifted={p.lifted}
        />
      )}
    </>
  );
}
