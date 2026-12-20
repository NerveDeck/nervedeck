// Ported from Kando (github.com/kando-menu/kando, src/menu-renderer/input-methods/
// gesture-detector.ts, input-method.ts, pointer-input.ts).
// SPDX-FileCopyrightText: Simon Schneegans <code@simonschneegans.de>
// SPDX-License-Identifier: MIT

import * as math from "./math";

export const ButtonState = { eReleased: 0, eClicked: 1, eDragged: 2 };
export const SelectionType = { eActiveItem: 0, eSubmenuOnly: 1, eParent: 2 };

/**
 * Detects marking-mode selections: emits `onSelection(coords)` when the pointer pauses
 * or makes a sharp turn after a long enough stroke.
 */
export class GestureDetector {
  minStrokeLength = 150;
  minStrokeAngle = 20;
  jitterThreshold = 10;
  pauseTimeout = 100;
  centerDeadZone = 50;
  fixedStrokeLength = 0;
  onSelection = () => {};

  strokeStart = null;
  strokeEnd = null;
  timeout = null;

  onMotionEvent(coords) {
    if (this.strokeStart === null) {
      this.strokeStart = coords;
      this.strokeEnd = coords;
      return;
    }
    const strokeDir = { x: this.strokeEnd.x - this.strokeStart.x, y: this.strokeEnd.y - this.strokeStart.y };
    const strokeLength = math.getLength(strokeDir);

    if (this.fixedStrokeLength > 0) {
      const minLength = this.fixedStrokeLength + this.centerDeadZone;
      if (strokeLength > minLength) {
        const ideal = {
          x: this.strokeStart.x + (strokeDir.x / strokeLength) * minLength,
          y: this.strokeStart.y + (strokeDir.y / strokeLength) * minLength,
        };
        this.reset(ideal);
        this.onSelection(ideal);
      }
      this.strokeEnd = coords;
      return;
    }

    if (strokeLength <= this.minStrokeLength) {
      this.strokeEnd = coords;
      return;
    }

    const tipDir = { x: coords.x - this.strokeEnd.x, y: coords.y - this.strokeEnd.y };
    const tipLength = math.getLength(tipDir);
    if (tipLength > this.jitterThreshold) {
      if (this.timeout !== null) {
        clearTimeout(this.timeout);
        this.timeout = null;
      }
      const angle = Math.acos(
        ((tipDir.x / tipLength) * strokeDir.x) / strokeLength + ((tipDir.y / tipLength) * strokeDir.y) / strokeLength,
      );
      if ((angle * 180) / Math.PI > this.minStrokeAngle) {
        const corner = this.strokeEnd;
        this.reset(corner);
        this.onSelection(corner);
        return;
      }
      this.strokeEnd = coords;
    }

    if (this.timeout === null) {
      this.timeout = setTimeout(() => {
        this.reset(coords);
        this.onSelection(coords);
      }, this.pauseTimeout);
    }
  }

  reset(lastCorner = null) {
    if (this.timeout !== null) {
      clearTimeout(this.timeout);
      this.timeout = null;
    }
    this.strokeStart = lastCorner;
    this.strokeEnd = lastCorner;
  }
}

/**
 * Mouse input with Kando's selection modes: point and click, marking mode (drag and
 * release / pause / turn), turbo mode (move while a key is held) and hover mode.
 *
 * NerveDeck difference: the overlay window never has focus, so held keys come from the input
 * hooks. `modifierHeld()` reports whether any modifier is down (from those keys or from
 * the pointer event's own flags).
 */
export class PointerInput {
  dragThreshold = 15;
  enableMarkingMode = true;
  enableTurboMode = true;
  enableHoverMode = false;
  hoverModeNeedsConfirmation = false;
  gestureDetector = new GestureDetector();
  modifierHeld = () => false;

  stateCallback = () => {};
  selectCallback = () => {};
  closeCallback = () => {};

  pointerPosition = { x: 0, y: 0 };
  buttonState = ButtonState.eReleased;
  deferredTurboMode = false;
  clickPosition = { x: 0, y: 0 };
  keydownPosition = { x: 0, y: 0 };
  centerPosition = { x: 0, y: 0 };
  centerRadius = 0;
  ignoreMotionEvents = 0;
  /** A frame is pending since the last processed move; `latestMotion` waits for it. */
  motionFrame = 0;
  latestMotion = null;
  /** Right / back button pressed over the menu (its action runs on release). */
  secondaryDown = null;

  constructor() {
    // Hover mode selects anything hovered; marking/turbo gestures only open submenus.
    this.gestureDetector.onSelection = (position) => {
      this.selectCallback(
        position,
        this.enableHoverMode && !this.hoverModeNeedsConfirmation ? SelectionType.eActiveItem : SelectionType.eSubmenuOnly,
      );
    };
  }

  onUpdateState(callback) { this.stateCallback = callback; }
  onSelection(callback) { this.selectCallback = callback; }
  onCloseMenu(callback) { this.closeCallback = callback; }

  setCurrentCenter(center, radius) {
    this.update(center, center, this.buttonState);
    this.gestureDetector.reset();
    this.gestureDetector.onMotionEvent(center);
    this.keydownPosition = center;
    this.centerRadius = radius;
  }

  onShowMenu(deferTurboMode) {
    this.ignoreMotionEvents = 0;
    // A move left over from the last open must not land on this one.
    this.latestMotion = null;
    this.buttonState = ButtonState.eReleased;
    this.secondaryDown = null;
    this.deferredTurboMode = deferTurboMode;
  }

  /**
   * At most one move is processed per frame: the first right away, then the newest one that
   * arrived during the frame (Kando dropped those, so a pointer that stopped mid-frame left
   * the hover on where it had been).
   */
  onMotionEvent(event) {
    event.preventDefault();
    event.stopPropagation();
    if (this.ignoreMotionEvents > 0) {
      this.ignoreMotionEvents--;
      return;
    }
    if (this.motionFrame) {
      this.latestMotion = event;
      return;
    }
    this.processMotion(event);
    const flush = () => {
      const pending = this.latestMotion;
      this.latestMotion = null;
      if (pending) {
        this.processMotion(pending);
        this.motionFrame = requestAnimationFrame(flush);
      } else {
        this.motionFrame = 0;
      }
    };
    this.motionFrame = requestAnimationFrame(flush);
  }

  processMotion(event) {
    const inClickZone =
      this.clickPosition && math.getDistance(this.pointerPosition, this.clickPosition) < this.dragThreshold;

    let newButtonState = this.buttonState;
    if (this.buttonState === ButtonState.eClicked && !inClickZone) {
      newButtonState = this.enableMarkingMode ? ButtonState.eDragged : ButtonState.eReleased;
    }

    // Turbo mode stays off until every key held when the menu opened is released.
    if (this.deferredTurboMode && !this.modifierHeld(event)) this.deferredTurboMode = false;

    const canEnterTurboMode =
      (this.enableTurboMode || this.enableHoverMode) &&
      !this.deferredTurboMode &&
      this.buttonState !== ButtonState.eDragged;
    if (canEnterTurboMode && (this.enableHoverMode || this.modifierHeld(event))) {
      if (math.getDistance(this.pointerPosition, this.keydownPosition) > this.dragThreshold) {
        newButtonState = ButtonState.eDragged;
      }
    }

    this.update({ x: event.clientX, y: event.clientY }, this.centerPosition, newButtonState);
    if (this.buttonState === ButtonState.eDragged) this.gestureDetector.onMotionEvent(this.pointerPosition);
  }

  onPointerDownEvent(event) {
    event.preventDefault();
    event.stopPropagation();
    // NerveDeck: right click and the back button act on release (Kando: on press). Closing
    // on the press hands focus back while the button is still down, and the app
    // underneath (a game) then sees the click.
    if (event.button === 2 || event.button === 3) {
      this.secondaryDown = event.button;
      return;
    }
    this.clickPosition = { x: event.clientX, y: event.clientY };
    this.update(this.clickPosition, this.centerPosition, ButtonState.eClicked);
    this.gestureDetector.reset();
  }

  onPointerUpEvent(event) {
    event.preventDefault();
    event.stopPropagation();
    if (event.button === 2 || event.button === 3) {
      // Only a press that began over the menu counts.
      const pressed = this.secondaryDown === event.button;
      this.secondaryDown = null;
      if (pressed && event.button === 2) this.closeCallback();
      else if (pressed) this.selectCallback(this.pointerPosition, SelectionType.eParent);
      return;
    }
    this.gestureDetector.reset();
    const clickSelection = this.buttonState === ButtonState.eClicked;
    // Marking-mode releases over the center don't select.
    const markingModeSelection =
      this.buttonState === ButtonState.eDragged &&
      math.getDistance(this.pointerPosition, this.centerPosition) > this.centerRadius;
    if (clickSelection || markingModeSelection) {
      this.selectCallback(this.pointerPosition, SelectionType.eActiveItem);
    }
    this.clickPosition = null;
    this.update({ x: event.clientX, y: event.clientY }, this.centerPosition, ButtonState.eReleased);
  }

  /** The press was used up elsewhere (a held key): its release selects nothing. */
  cancelPress() {
    this.gestureDetector.reset();
    this.clickPosition = null;
    this.buttonState = ButtonState.eReleased;
  }

  onKeyDownEvent() {
    if (!this.deferredTurboMode) this.keydownPosition = { ...this.pointerPosition };
  }

  /** A key was released; `anyModifierHeld` is the modifier state after the release. */
  onKeyUpEvent(anyModifierHeld) {
    // Hover mode selects by itself; a key release must not skip its confirmation click.
    if (!this.enableTurboMode || this.enableHoverMode || anyModifierHeld) return;
    this.deferredTurboMode = false;
    const triggerSelection =
      this.buttonState === ButtonState.eDragged &&
      math.getDistance(this.pointerPosition, this.centerPosition) > this.centerRadius;
    if (triggerSelection) {
      this.gestureDetector.reset();
      this.selectCallback(this.pointerPosition, SelectionType.eActiveItem);
    }
    this.update(this.pointerPosition, this.centerPosition, ButtonState.eReleased);
  }

  update(pointer, center, button) {
    if (
      this.centerPosition.x === center.x &&
      this.centerPosition.y === center.y &&
      this.buttonState === button &&
      this.pointerPosition.x === pointer.x &&
      this.pointerPosition.y === pointer.y
    ) {
      return;
    }
    this.centerPosition = center;
    this.buttonState = button;
    this.pointerPosition = pointer;
    const toPointer = math.subtract(pointer, center);
    this.stateCallback({
      button,
      absolutePosition: pointer,
      relativePosition: toPointer,
      distance: math.getLength(toPointer),
      angle: math.getAngle(toPointer),
    });
  }
}
