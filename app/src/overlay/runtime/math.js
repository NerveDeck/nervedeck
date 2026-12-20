// Ported from Kando (github.com/kando-menu/kando, src/common/math/index.ts).
// SPDX-FileCopyrightText: Simon Schneegans <code@simonschneegans.de>
// SPDX-License-Identifier: MIT
//
// Angles are in degrees: 0° is up, 90° right, 180° down, 270° left.

export const clamp = (value, min, max) => Math.min(Math.max(value, min), max);
export const toDegrees = (radians) => (radians * 180) / Math.PI;
export const toRadians = (degrees) => (degrees * Math.PI) / 180;
export const getLength = (v) => Math.sqrt(v.x * v.x + v.y * v.y);
export const getDistance = (a, b) => getLength({ x: a.x - b.x, y: a.y - b.y });
export const dot = (a, b) => a.x * b.x + a.y * b.y;
export const add = (a, b) => ({ x: a.x + b.x, y: a.y + b.y });
export const subtract = (a, b) => ({ x: a.x - b.x, y: a.y - b.y });
export const multiply = (v, s) => ({ x: v.x * s, y: v.y * s });

/** Whether `b` is in the clockwise hemisphere of `a`. */
export const isClockwise = (a, b) => a.x * b.y - a.y * b.x < 0;

export function getDistanceToLineSegment(point, lineStart, lineEnd) {
  const lineVec = subtract(lineEnd, lineStart);
  const lineLength = getLength(lineVec);
  const lineDir = multiply(lineVec, 1 / lineLength);
  const projection = dot(subtract(point, lineStart), lineDir);
  if (projection < 0) return getDistance(point, lineStart);
  if (projection > lineLength) return getDistance(point, lineEnd);
  return getDistance(point, add(lineStart, multiply(lineDir, projection)));
}

/** Shortest angular difference, 0°..180°. */
export function getAngularDifference(a, b) {
  const diff = Math.abs((a % 360) - (b % 360));
  return Math.min(diff, 360 - diff);
}

/** The angle equivalent (mod 360) to `angle` that is closest to `to`. */
export function getClosestEquivalentAngle(angle, to) {
  if (to != null && Math.abs(to - angle) > 180) {
    angle += Math.round((to - angle) / 360) * 360;
  }
  return angle;
}

export function getEquivalentAngleSmallerThan(angle, than) {
  if (than != null) angle += Math.floor((than - angle) / 360) * 360;
  return angle;
}

export function getEquivalentAngleLargerThan(angle, than) {
  if (than != null) angle += Math.ceil((than - angle) / 360) * 360;
  return angle;
}

export function isAngleBetween(angle, start, end) {
  return (
    (angle > start && angle <= end) ||
    (angle - 360 > start && angle - 360 <= end) ||
    (angle + 360 > start && angle + 360 <= end)
  );
}

export function normalizeConsequtiveAngles(start, center, end) {
  center = center % 360;
  return [getEquivalentAngleSmallerThan(start, center), center, getEquivalentAngleLargerThan(end, center)];
}

export function getAngle(vec) {
  const angle = (toDegrees(Math.atan2(vec.y, vec.x)) + 90) % 360;
  return angle < 0 ? 360 + angle : angle;
}

export function getDirection(angle, length) {
  const radians = toRadians(angle - 90);
  return { x: Math.cos(radians) * length, y: Math.sin(radians) * length };
}

/**
 * Normalizes locked (fixed) angles in place: the first lies in [0, 360), the rest
 * increase monotonically; duplicates and angles past first + 360° are dropped.
 */
export function fixFixedAngles(items) {
  if (!items) return;
  let firstAngle;
  let lastAngle;
  items.forEach((item) => {
    if (item.angle != undefined) {
      if (lastAngle == undefined) {
        item.angle = getEquivalentAngleLargerThan(item.angle, 0);
        firstAngle = item.angle;
      } else {
        item.angle = getEquivalentAngleLargerThan(item.angle, lastAngle);
      }
      lastAngle = item.angle;
    }
  });
  if (firstAngle == undefined) return;

  let lastIndex = -1;
  items.forEach((item, index) => {
    if (item.angle != undefined) {
      if (lastIndex >= 0 && item.angle === items[lastIndex].angle) delete item.angle;
      else lastIndex = index;
    }
  });

  const maxAngle = firstAngle + 360;
  items.forEach((item) => {
    if (item.angle != undefined && item.angle >= maxAngle) delete item.angle;
  });
}

/**
 * Computes a direction for every item. Items with an `angle` keep it (locked); the
 * others are spread evenly between them. With `parentAngle`, space is reserved for
 * the back link to the parent.
 */
export function computeItemAngles(items, parentAngle) {
  const itemAngles = [];
  if (!items || items.length == 0) return itemAngles;

  const fixedAngles = [];
  items.forEach((item, index) => {
    if (item.angle != undefined && item.angle >= 0) fixedAngles.push({ angle: item.angle, index });
  });

  // Nudge a locked item that sits exactly on the parent link.
  if (parentAngle != undefined) {
    for (const fixed of fixedAngles) {
      if (Math.abs(fixed.angle - parentAngle) < 0.0001) fixed.angle += 0.1;
    }
  }

  // Locked angles must increase; a smaller follower is ignored.
  for (let i = 0; i < fixedAngles.length - 1; ) {
    if (fixedAngles[i].angle > fixedAngles[i + 1].angle) fixedAngles.splice(i + 1, 1);
    else ++i;
  }

  if (fixedAngles.length == 0) {
    let firstAngle = 0;
    if (parentAngle != undefined) {
      const wedgeSize = 360 / (items.length + 1);
      let minAngle = 360;
      for (let i = 0; i < items.length; i++) {
        minAngle = Math.min(minAngle, (parentAngle + (i + 1) * wedgeSize) % 360);
      }
      firstAngle = minAngle;
    }
    fixedAngles.push({ angle: firstAngle, index: 0 });
    itemAngles[0] = firstAngle;
  }

  for (let i = 0; i < fixedAngles.length; i++) {
    const wedgeBeginIndex = fixedAngles[i].index;
    const wedgeBeginAngle = fixedAngles[i].angle;
    const wedgeEndIndex = fixedAngles[(i + 1) % fixedAngles.length].index;
    let wedgeEndAngle = fixedAngles[(i + 1) % fixedAngles.length].angle;

    itemAngles[wedgeBeginIndex] = wedgeBeginAngle;
    if (wedgeEndAngle <= wedgeBeginAngle) wedgeEndAngle += 360;

    let wedgeItemCount = (wedgeEndIndex - wedgeBeginIndex - 1 + items.length) % items.length;
    let parentInWedge = false;
    if (parentAngle != undefined) {
      if (parentAngle < wedgeBeginAngle) parentAngle += 360;
      parentInWedge = parentAngle > wedgeBeginAngle && parentAngle < wedgeEndAngle;
      if (parentInWedge) wedgeItemCount += 1;
    }

    const wedgeItemGap = (wedgeEndAngle - wedgeBeginAngle) / (wedgeItemCount + 1);
    let index = (wedgeBeginIndex + 1) % items.length;
    let count = 1;
    let parentGapRequired = parentInWedge;

    while (index != wedgeEndIndex) {
      let itemAngle = wedgeBeginAngle + wedgeItemGap * count;
      if (parentGapRequired && itemAngle + wedgeItemGap / 2 - parentAngle > 0) {
        count += 1;
        itemAngle = wedgeBeginAngle + wedgeItemGap * count;
        parentGapRequired = false;
      }
      itemAngles[index] = itemAngle % 360;
      index = (index + 1) % items.length;
      count += 1;
    }
  }

  return itemAngles;
}

/** Degrees a dial's scale sweeps; the rest is the gap around the back link. */
export const DIAL_SWEEP = 300;

/**
 * Directions of the ticks on a dial's scale: evenly spaced over a fixed sweep, clockwise,
 * with the gap centered on the back link to the parent.
 */
export function computeDialAngles(count, parentAngle, sweep = DIAL_SWEEP) {
  if (count <= 1) return count === 1 ? [(parentAngle + 180) % 360] : [];
  const start = parentAngle + (360 - sweep) / 2;
  return Array.from({ length: count }, (_, i) => (start + (i * sweep) / (count - 1)) % 360);
}

function cropWedge(start, center, end, cropAngle) {
  if (isAngleBetween(cropAngle, start, center)) start = cropAngle;
  if (isAngleBetween(cropAngle, center, end)) end = cropAngle;
  return [start, end];
}

function scaleWedge(start, center, end, scale) {
  return [center - (center - start) * scale, center + (end - center) * scale];
}

/** Start/end angles of each item's selection wedge, plus the parent wedge if any. */
export function computeItemWedges(itemAngles, parentAngle) {
  if (itemAngles.length === 0 && parentAngle === undefined) return { itemWedges: [] };
  if (itemAngles.length === 0) {
    return { itemWedges: [], parentWedge: { start: parentAngle - 180, end: parentAngle + 180 } };
  }
  if (itemAngles.length === 1 && parentAngle === undefined) {
    return { itemWedges: [{ start: 0, end: 360 }] };
  }
  if (itemAngles.length === 1) {
    let [start, center, end] = normalizeConsequtiveAngles(parentAngle, itemAngles[0], parentAngle + 360);
    [start, end] = scaleWedge(start, center, end, 0.5);
    return { itemWedges: [{ start, end }], parentWedge: { start: end, end: start + 360 } };
  }

  const itemWedges = [];
  let parentStart;
  let parentEnd;
  for (let i = 0; i < itemAngles.length; i++) {
    let [start, center, end] = normalizeConsequtiveAngles(
      itemAngles[(i + itemAngles.length - 1) % itemAngles.length],
      itemAngles[i],
      itemAngles[(i + 1) % itemAngles.length],
    );
    if (parentAngle !== undefined) {
      if (isAngleBetween(parentAngle, start, center)) parentStart = start;
      else if (isAngleBetween(parentAngle, center, end)) parentEnd = end;
      [start, end] = cropWedge(start, center, end, parentAngle);
      [start, center, end] = normalizeConsequtiveAngles(start, center, end);
    }
    [start, end] = scaleWedge(start, center, end, 0.5);
    itemWedges.push({ start, end });
  }

  if (parentAngle !== undefined && parentStart !== undefined && parentEnd !== undefined) {
    [parentStart, parentAngle, parentEnd] = normalizeConsequtiveAngles(parentStart, parentAngle, parentEnd);
    [parentStart, parentEnd] = scaleWedge(parentStart, parentAngle, parentEnd, 0.5);
    return { itemWedges, parentWedge: { start: parentStart, end: parentEnd } };
  }
  return { itemWedges };
}

/** Moves a menu center so a menu of `radius` stays inside the window. */
export function clampToMonitor(position, radius, monitorSize) {
  return {
    x: Math.floor(clamp(position.x, radius, monitorSize.x - radius)),
    y: Math.floor(clamp(position.y, radius, monitorSize.y - radius)),
  };
}
