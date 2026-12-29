import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useAppStore } from "@/stores/app";
import { SessionsPage } from "../SessionsPage";

class ResizeObserverMock {
  private callback: ResizeObserverCallback;
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
  }
  observe(target: Element) {
    this.callback(
      [
        {
          target,
          contentRect: {
            width: 1200,
            height: 800,
            top: 0,
            left: 0,
            bottom: 800,
            right: 1200,
            x: 0,
            y: 0,
            toJSON: () => ({}),
          },
          borderBoxSize: [{ inlineSize: 1200, blockSize: 800 }],
          contentBoxSize: [{ inlineSize: 1200, blockSize: 800 }],
          devicePixelContentBoxSize: [{ inlineSize: 1200, blockSize: 800 }],
        } as unknown as ResizeObserverEntry,
      ],
      this as unknown as ResizeObserver,
    );
  }
  unobserve() {}
  disconnect() {}
}

beforeAll(() => {
  vi.stubGlobal("ResizeObserver", ResizeObserverMock);
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false,
    }),
  });
  Element.prototype.scrollIntoView = vi.fn();
  Element.prototype.scrollTo = vi.fn() as unknown as typeof Element.prototype.scrollTo;
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 1200 });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get: () => 800 });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 1200 });
  Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 800 });
  Object.defineProperty(HTMLElement.prototype, "getBoundingClientRect", {
    configurable: true,
    value: () => ({
      width: 1200,
      height: 800,
      top: 0,
      left: 0,
      bottom: 800,
      right: 1200,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    }),
  });
});

beforeEach(() => {
  localStorage.clear();
  useAppStore.setState({
    selectedSessionId: null,
    explorerProjectId: null,
    route: "sessions",
    isRefreshing: false,
    focusSearchRequest: 0,
  });
});

afterEach(() => {
  cleanup();
});

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 0 } },
  });
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <SessionsPage />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

describe("SessionsPage", () => {
  it("lists sessions, selects one and renders its transcript", async () => {
    renderPage();
    expect(await screen.findByText("7 sessions across all agents")).toBeInTheDocument();
    const row = await screen.findByRole("option", { name: /Add rate limiting to the checkout API/ });
    expect(row).toHaveAttribute("aria-selected", "false");
    expect(screen.getByText("Select a session")).toBeInTheDocument();

    fireEvent.click(row);
    expect(row).toHaveAttribute("aria-selected", "true");

    // Reader header and transcript content.
    expect(await screen.findByRole("heading", { name: "Add rate limiting to the checkout API" })).toBeInTheDocument();
    expect(await screen.findByText(/Add rate limiting to the checkout endpoint/)).toBeInTheDocument();
    expect(screen.getByText("End of transcript · 6 messages")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();

    // Filter out assistant tool changes.
    fireEvent.click(screen.getByRole("radio", { name: "Chat" }));
    expect(screen.getByText(/Add rate limiting to the checkout endpoint/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("radio", { name: "Changes" }));
    expect(screen.getByRole("button", { name: /Edit/ })).toBeInTheDocument();

    // Outline panel opens and lists turns.
    fireEvent.click(screen.getByRole("button", { name: "Show outline" }));
    const outline = screen.getByRole("complementary", { name: "Transcript outline" });
    expect(within(outline).getByText("Outline")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Hide outline" }));
  });

  it("searches with debounce, clears on Escape and shows no-match state", async () => {
    renderPage();
    await screen.findByText("7 sessions across all agents");
    const input = screen.getByRole("searchbox", { name: "Search sessions" });
    fireEvent.change(input, { target: { value: "rate limiting" } });
    expect(await screen.findByText("1 session across all agents")).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /Add rate limiting/ })).toBeInTheDocument();

    fireEvent.change(input, { target: { value: "nothing-matches-this" } });
    expect(await screen.findByText("No matches")).toBeInTheDocument();
    const clearButtons = screen.getAllByRole("button", { name: "Clear search" });
    fireEvent.click(clearButtons.find((button) => button.textContent === "Clear search") ?? clearButtons[0]);
    await waitFor(() => expect(input).toHaveValue(""));
    expect(await screen.findByText("7 sessions across all agents")).toBeInTheDocument();

    fireEvent.change(input, { target: { value: "zzz" } });
    await screen.findByText("No matches");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(input).toHaveValue("");
  });

  it("navigates sessions with arrow keys", async () => {
    renderPage();
    await screen.findByText("7 sessions across all agents");
    const listbox = screen.getByRole("listbox", { name: "Sessions" });
    listbox.focus();
    fireEvent.keyDown(listbox, { key: "ArrowDown" });
    await waitFor(() =>
      expect(screen.getByRole("option", { name: /Add rate limiting to the checkout API/ })).toHaveAttribute("aria-selected", "true"),
    );
    fireEvent.keyDown(listbox, { key: "ArrowDown" });
    await waitFor(() =>
      expect(screen.getByRole("option", { name: /Find every place that authenticates API keys/ })).toHaveAttribute("aria-selected", "true"),
    );
    fireEvent.keyDown(listbox, { key: "End" });
    await waitFor(() => expect(screen.getByRole("heading", { name: "Move invoices to the new schema" })).toBeInTheDocument());
  });

  it("applies explorerProjectId as a removable project filter", async () => {
    useAppStore.setState({ explorerProjectId: "project:3333333333333333" });
    renderPage();
    expect(await screen.findByText("Filtered to billing-service · 1 session")).toBeInTheDocument();
    expect(useAppStore.getState().explorerProjectId).toBeNull();
    expect(screen.getByRole("button", { name: "Clear project filter" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Clear project filter" }));
    expect(await screen.findByText("7 sessions across all agents")).toBeInTheDocument();
  });

  it("focuses search when focusSearchRequest increments", async () => {
    renderPage();
    await screen.findByText("7 sessions across all agents");
    const input = screen.getByRole("searchbox", { name: "Search sessions" });
    expect(input).not.toHaveFocus();
    act(() => {
      useAppStore.getState().requestSearchFocus();
    });
    await waitFor(() => expect(input).toHaveFocus());
  });
});
