import React from "react";

interface HighlightTextProps {
  text: string;
  indices: number[];
}

export const HighlightText: React.FC<HighlightTextProps> = ({ text, indices }) => {
  if (!indices || indices.length === 0) {
    return <>{text}</>;
  }

  const chars = Array.from(text);
  const matchSet = new Set(indices);
  const parts: React.ReactNode[] = [];
  let i = 0;

  while (i < chars.length) {
    const isMatch = matchSet.has(i);
    let j = i + 1;
    while (j < chars.length && matchSet.has(j) === isMatch) {
      j++;
    }
    const segment = chars.slice(i, j).join("");
    if (isMatch) {
      parts.push(
        <mark key={i} className="match-hl">
          {segment}
        </mark>
      );
    } else {
      parts.push(<React.Fragment key={i}>{segment}</React.Fragment>);
    }
    i = j;
  }

  return <>{parts}</>;
};
