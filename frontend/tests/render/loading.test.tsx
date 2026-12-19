import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { LoadingRows, SkeletonList } from "@/components/ui";

describe("SkeletonList", () => {
  it("is announced as a busy status naming what is being read", () => {
    render(<SkeletonList rows={2} what="the bot roster" />);
    const status = screen.getByRole("status");
    expect(status).toHaveAttribute("aria-busy", "true");
    expect(status).toHaveAttribute("aria-live", "polite");
    expect(status).toHaveTextContent("Reading the bot roster…");
    expect(status.querySelectorAll(".animate-pulse")).toHaveLength(2);
  });

  it("defaults to four rows of content", () => {
    render(<SkeletonList />);
    const status = screen.getByRole("status");
    expect(status).toHaveTextContent("Reading content…");
    expect(status.querySelectorAll(".animate-pulse")).toHaveLength(4);
  });
});

describe("LoadingRows", () => {
  it("is announced as a busy status naming the route it reads", () => {
    render(<LoadingRows what="conversations" rows={1} />);
    const status = screen.getByRole("status");
    expect(status).toHaveAttribute("aria-busy", "true");
    expect(status).toHaveAttribute("aria-live", "polite");
    expect(status).toHaveTextContent("Reading conversations…");
    expect(status.querySelectorAll(".animate-pulse")).toHaveLength(1);
  });
});
