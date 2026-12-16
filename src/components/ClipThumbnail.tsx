import React, { useEffect, useState } from "react";
import { Image as ImageIcon } from "lucide-react";
import { api } from "../api";

interface ClipThumbnailProps {
  path: string | null;
  alt: string;
}

export const ClipThumbnail: React.FC<ClipThumbnailProps> = ({ path, alt }) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [path]);

  if (!path || failed) {
    return (
      <div className="clip-kind-badge">
        <ImageIcon size={14} />
      </div>
    );
  }

  return (
    <div className="clip-thumb-box">
      <img
        src={api.blobUrl(path)}
        alt={alt}
        className="clip-thumb-img"
        decoding="async"
        loading="lazy"
        onError={() => setFailed(true)}
      />
    </div>
  );
};
