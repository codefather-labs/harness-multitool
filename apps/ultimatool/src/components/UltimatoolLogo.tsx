/**
 * Official Harness Ultimatool 7-star "U" constellation mark (CON-243).
 * Scales cleanly from 16px tray/titlebar up to 96px splash centerpiece in both Dark & Light themes.
 */
export function UltimatoolLogo({ size = 28 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      aria-label="Harness Ultimatool Constellation Logo"
    >
      <defs>
        <linearGradient id="ult-bg" x1="6" y1="6" x2="58" y2="58" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#121826" />
          <stop offset="100%" stopColor="#090c12" />
        </linearGradient>
        <linearGradient id="ult-line" x1="16" y1="14" x2="48" y2="50" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#f59e0b" />
          <stop offset="55%" stopColor="#fbbf24" />
          <stop offset="100%" stopColor="#38bdf8" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="60" height="60" rx="14" fill="url(#ult-bg)" stroke="#f59e0b" strokeOpacity="0.42" strokeWidth="1.5" />
      {/* Constellation lines forming stylized U */}
      <path
        d="M17 16 L17 34 L24 46 L32 49 L40 46 L47 34 L47 16"
        stroke="url(#ult-line)"
        strokeWidth="2.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {/* Subtle cross-constellation orbital link */}
      <path d="M17 34 L47 34" stroke="#38bdf8" strokeOpacity="0.35" strokeWidth="1.2" strokeDasharray="2 3" />
      {/* 7 glowing constellation stars */}
      <circle cx="17" cy="16" r="3.2" fill="#fbbf24" />
      <circle cx="17" cy="34" r="2.6" fill="#f59e0b" />
      <circle cx="24" cy="46" r="2.8" fill="#fbbf24" />
      <circle cx="32" cy="49" r="3.4" fill="#38bdf8" />
      <circle cx="40" cy="46" r="2.8" fill="#fbbf24" />
      <circle cx="47" cy="34" r="2.6" fill="#f59e0b" />
      <circle cx="47" cy="16" r="3.2" fill="#38bdf8" />
    </svg>
  );
}
