import { afterEach, describe, expect, it } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useAppStore } from "@/stores/app";
import type { IndexHealth } from "@/lib/types";
import { UltraContextBanner } from "../UltraContextBanner";

function health(overrides: Partial<IndexHealth> = {}): IndexHealth {
  return {
    status: "healthy",
    step: "ready",
    detail: "UltraContext is healthy.",
    apiHost: "127.0.0.1:18787",
    lastIngestAt: null,
    sessionCounts: {},
    logExcerpt: "",
    ...overrides,
  };
}

function renderBanner() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <UltraContextBanner />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  cleanup();
  useAppStore.setState({ indexHealth: null, route: "sessions" });
});

describe("UltraContextBanner", () => {
  it("stays hidden when UltraContext is healthy", () => {
    useAppStore.setState({ indexHealth: health() });
    const { container } = renderBanner();
    expect(container).toBeEmptyDOMElement();
  });

  it("shows required failure state, reveals the log and opens settings", () => {
    useAppStore.setState({
      indexHealth: health({
        status: "failed",
        step: "cli",
        detail: "Node.js 22 is required to run UltraContext.",
        logExcerpt: "runtime log line",
      }),
    });
    renderBanner();
    expect(screen.getByText("UltraContext unavailable")).toBeInTheDocument();
    expect(screen.getByText("Required")).toBeInTheDocument();
    expect(screen.getByText("Node.js 22 is required to run UltraContext.")).toBeInTheDocument();
    expect(screen.queryByText("runtime log line")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /log/i }));
    expect(screen.getByText("runtime log line")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /open ultracontext settings/i }));
    expect(useAppStore.getState().route).toBe("settings");
  });

  it("shows setup progress while starting", () => {
    useAppStore.setState({
      indexHealth: health({ status: "starting", step: "compose", detail: "Starting Postgres" }),
    });
    renderBanner();
    expect(screen.getByText("Setting up UltraContext")).toBeInTheDocument();
    expect(screen.getByText("compose")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /retry/i })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^stop$/i })).not.toBeInTheDocument();
  });
});
