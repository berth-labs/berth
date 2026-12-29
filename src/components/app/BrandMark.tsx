export function BrandMark({ size = 24 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 1024 1024" aria-hidden className="shrink-0">
      <rect width="1024" height="1024" rx="220" fill="#FBF4E8" />
      <rect x="286" y="240" width="104" height="500" rx="52" fill="#2F2B86" />
      <rect x="338" y="272" width="368" height="192" rx="96" fill="#2F2B86" />
      <rect x="338" y="502" width="410" height="192" rx="96" fill="#2F2B86" />
      <rect x="430" y="330" width="190" height="50" rx="25" fill="#FBF4E8" />
      <rect x="430" y="568" width="232" height="50" rx="25" fill="#FBF4E8" />
      <path
        d="M200 764 Q278 712 356 764 T512 764 T668 764 T824 764"
        fill="none"
        stroke="#F7744A"
        strokeWidth="54"
        strokeLinecap="round"
      />
    </svg>
  );
}
