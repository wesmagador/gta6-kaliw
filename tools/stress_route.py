#!/usr/bin/env python3
"""Regenerate the offline camera stress route from a local directed vehicle lane graph.

Requires NumPy. Pass a JSON graph with flat "nodes" and "links" arrays, such as
a JSON lane graph exported from the title's path data. Nodes need
position, address, kind, first_link and num_links. Links need target and
lanes_from. Keep the local export outside version control.

    python3 tools/stress_route.py LANES > config/flight-stress.txt
    pengvin benchmark check-route config/flight-stress.txt
"""

import argparse
import heapq
import json
import math
from pathlib import Path
import sys

import numpy as np


SPATIAL_STEP_M = 0.5
POSE_STEP_S = 0.125
LEAD_IN_OFFSET_S = 4
WARMUP_S = 8
SMOOTHING_M = 42
CORNER_ACCEL_MPS2 = 4.7
CRUISE_MPS = 44
CAMERA_HEIGHT_M = 5.25
# (ramp_start_s, hold_start_s, hold_end_s, ramp_end_s, lift_m); one per elevated span crest.
HEIGHT_CLEARANCES = (
    (0.0, 0.0, 4.0, 9.0, 5.0),
    (15.0, 20.0, 28.0, 34.0, 7.0),
    (73.0, 77.0, 87.5, 93.5, 7.0),
    (102.4, 104.9, 104.9, 107.4, 7.0),
    (107.6, 110.2, 110.2, 112.7, 7.0),
    (118.5, 121.0, 121.0, 124.0, 7.0),
    (161.0, 166.0, 182.0, 188.0, 7.0),
)
MAX_LANE_OFFSET_M = 14
PROBE_SITES = (
    (1433.165, 2659.647),
    (1371.416, 2744.028),
    (1377.275, 2504.388),
    (1478.490, 2663.090),
    (1479.599, 2662.513),
)
PROBE_EXCLUSION_M = 974
MAX_ANCHOR_ERROR_M = 2
COOLDOWN_START = (-1282, 501, 15)
CONTROL_POINTS = (
    (252, 242, 2),
    (1719, 482, 2),
    (300, 1198, 3),
    (-512, 1151, 1),
    COOLDOWN_START,
    (-1429, 454, 16),
)


def lane_graph(lanes):
    nodes, links = lanes["nodes"], lanes["links"]
    points = np.array([node["position"] for node in nodes], dtype=float)
    index = {tuple(node["address"]): i for i, node in enumerate(nodes) if node["kind"] == 1}
    outgoing = [[] for _ in nodes]
    for a in index.values():
        first = nodes[a]["first_link"]
        for link in links[first:first + nodes[a]["num_links"]]:
            b = index.get(tuple(link["target"]))
            if b is not None and link["lanes_from"] > 0:
                delta = points[b] - points[a]
                metres = math.hypot(*delta[:2])
                if 0.25 < metres < 500 and abs(delta[2]) < 0.13 * metres + 0.3:
                    outgoing[a].append((b, metres))
    return points, outgoing


def shortest_path(outgoing, start, end):
    pending = [(0.0, start)]
    distance = {start: 0.0}
    previous = {}
    while pending:
        metres, node = heapq.heappop(pending)
        if node == end:
            path = [end]
            while path[-1] != start:
                path.append(previous[path[-1]])
            return path[::-1]
        if metres != distance[node]:
            continue
        for successor, length in outgoing[node]:
            cost = metres + length
            if cost < distance.get(successor, math.inf):
                distance[successor] = cost
                previous[successor] = node
                heapq.heappush(pending, (cost, successor))
    raise ValueError(f"no directed lane path from node {start} to node {end}")


def route_points(points, outgoing, anchors):
    eligible = np.array([i for i, links in enumerate(outgoing) if links])
    selected = []
    for anchor in anchors:
        distances = np.linalg.norm(points[eligible] - anchor, axis=1)
        nearest = np.argmin(distances)
        if distances[nearest] > MAX_ANCHOR_ERROR_M:
            raise ValueError(f"no vehicle lane found near control point {anchor}")
        selected.append(int(eligible[nearest]))

    route = [selected[0]]
    for start, end in zip(selected, selected[1:]):
        route.extend(shortest_path(outgoing, start, end)[1:])
    if len(set(route)) != len(route):
        raise ValueError("the directed lane chain visits a node more than once")
    return points[route]


def distance_along(xy):
    return np.r_[0, np.cumsum(np.linalg.norm(np.diff(xy, axis=0), axis=1))]


def sample_line(points, distances, at):
    return np.column_stack([np.interp(at, distances, axis) for axis in points.T])


def smooth(values, scale, *, power=2, edges="edge", reflect_type="even"):
    radius = math.ceil(4 * scale)
    weights = np.exp(-0.5 * np.abs(np.arange(-radius, radius + 1) / scale) ** power)
    weights /= weights.sum()
    options = {"reflect_type": reflect_type} if edges == "reflect" else {}
    return np.convolve(np.pad(values, radius, mode=edges, **options), weights, "valid")


def lane_projection(lane, camera):
    indices = np.clip(
        np.arange(len(lane))[:, None] + np.arange(-65, 66), 0, len(lane) - 2
    )
    starts = lane[indices]
    delta = lane[indices + 1] - starts
    relative = camera[:, None, :] - starts[:, :, :2]
    fraction = np.clip(
        np.sum(relative * delta[:, :, :2], axis=2)
        / np.sum(delta[:, :, :2] ** 2, axis=2), 0, 1
    )
    projected = starts + fraction[:, :, None] * delta
    offset = np.linalg.norm(projected[:, :, :2] - camera[:, None, :], axis=2)
    near = np.arange(len(lane)), offset.argmin(axis=1)
    return projected[near], (indices + fraction)[near], offset[near]


def speed_clock(distance, curvature, corner_accel, cruise):
    step = np.diff(distance)
    speed = np.clip(np.sqrt(corner_accel / np.maximum(curvature, 1e-8)), 18.9, cruise)
    speed[0] = 0
    for i, length in enumerate(step, 1):
        speed[i] = min(speed[i], math.sqrt(speed[i - 1] ** 2 + 2 * length * 4.8))
    speed[-1] = 0
    for i in range(len(step) - 1, -1, -1):
        speed[i] = min(speed[i], math.sqrt(speed[i + 1] ** 2 + 2 * step[i] * 4.8))
    ramp_distance = np.minimum(distance, distance[-1] - distance)
    blend = np.minimum(1, ramp_distance / 30)
    speed += blend * (smooth(speed, 6 / SPATIAL_STEP_M) - speed)
    seconds = np.r_[0, np.cumsum(2 * step / (speed[1:] + speed[:-1]))]
    ticks = math.ceil(seconds[-1] / POSE_STEP_S)
    return seconds * (ticks * POSE_STEP_S / seconds[-1]), np.arange(ticks + 1) * POSE_STEP_S


def smoothstep5(u):
    u = np.clip(u, 0.0, 1.0)
    return u * u * u * (10.0 + u * (-15.0 + 6.0 * u))


def clearance_lift(times):
    lift = np.zeros_like(times, dtype=float)
    for ramp_start, hold_start, hold_end, ramp_end, height in HEIGHT_CLEARANCES:
        if hold_start > ramp_start:
            up = smoothstep5((times - ramp_start) / (hold_start - ramp_start))
        else:
            up = np.where(times >= ramp_start, 1.0, 0.0)
        if ramp_end > hold_end:
            down = 1.0 - smoothstep5((times - hold_end) / (ramp_end - hold_end))
        else:
            down = np.where(times <= hold_end, 1.0, 0.0)
        lift += height * up * down
    return lift


def camera_poses(points, smoothing_m, corner_accel, cruise):
    distance = distance_along(points[:, :2])
    ticks = 1 + math.ceil(distance[-1] / SPATIAL_STEP_M)
    survey = sample_line(points, distance, np.linspace(0, distance[-1], ticks))
    xy = np.column_stack([
        smooth(axis, smoothing_m / SPATIAL_STEP_M, power=4, edges="reflect", reflect_type="odd")
        for axis in survey[:, :2].T
    ])
    nearest, progress, offset = lane_projection(survey, xy)
    if np.min(np.diff(progress)) < -1e-8:
        raise ValueError("the smoothed route runs backwards along the lane chain")
    if np.max(offset) > MAX_LANE_OFFSET_M:
        raise ValueError("a smoothed bend leaves the lane corridor")
    road_z = smooth(nearest[:, 2], 14 / SPATIAL_STEP_M)
    camera = np.column_stack([xy, road_z + CAMERA_HEIGHT_M])
    direction = np.gradient(camera, axis=0)
    heading = np.unwrap(np.arctan2(-direction[:, 0], direction[:, 1]))
    curvature = np.abs(np.gradient(heading)) / np.linalg.norm(direction[:, :2], axis=1)
    distance = distance_along(xy)
    clock, times = speed_clock(distance, curvature, corner_accel, cruise)
    along = np.interp(times, clock, distance)
    position = sample_line(camera, distance, along)
    position = np.column_stack([
        smooth(axis, 0.45 / POSE_STEP_S, edges="reflect") for axis in position.T
    ])
    delta = sample_line(direction, distance, along)
    yaw = np.rad2deg(np.unwrap(np.arctan2(-delta[:, 0], delta[:, 1])))
    rise = np.rad2deg(np.arctan2(delta[:, 2], np.linalg.norm(delta[:, :2], axis=1)))
    pitch = -3 + 5 * np.tanh(rise / 5)
    yaw = smooth(yaw, 0.95 / POSE_STEP_S, edges="reflect")
    pitch = smooth(pitch, 0.6 / POSE_STEP_S, edges="reflect")

    # Start on the moving portion of the approach.
    first = round(LEAD_IN_OFFSET_S / POSE_STEP_S)
    position = position[first:]
    route_times = np.arange(len(position)) * POSE_STEP_S
    lift = clearance_lift(route_times)
    if np.any(lift):
        position = position.copy()
        position[:, 2] += lift
        d_xy = np.linalg.norm(np.gradient(position[:, :2], POSE_STEP_S, axis=0), axis=1)
        d_z_old = np.gradient(position[:, 2] - lift, POSE_STEP_S)
        d_z_new = np.gradient(position[:, 2], POSE_STEP_S)
        rise_old = np.rad2deg(np.arctan2(d_z_old, np.maximum(d_xy, 1e-6)))
        rise_new = np.rad2deg(np.arctan2(d_z_new, np.maximum(d_xy, 1e-6)))
        pitch = pitch.copy()
        pitch[first:] += 5 * (np.tanh(rise_new / 5) - np.tanh(rise_old / 5))
    dx = position[:, None, :2] - np.array(PROBE_SITES)
    if np.min(np.linalg.norm(dx, axis=2)) < PROBE_EXCLUSION_M:
        raise ValueError("the route passes too close to a probed deck")
    spawn_z = np.interp(along[first], distance, nearest[:, 2])
    spawn = np.r_[position[0, :2], spawn_z]
    return spawn, np.column_stack([position, yaw[first:], pitch[first:]])


def write_route(file, player, poses):
    measured = round(WARMUP_S / POSE_STEP_S)
    cooldown = int(np.linalg.norm(poses[:, :2] - COOLDOWN_START[:2], axis=1).argmin())
    if not measured < cooldown < len(poses) - 1:
        raise ValueError("the route must have warmup, measured and moving cooldown segments")
    print("# Continuous camera benchmark through dense-city-v1.", file=file)
    print("# Regenerate with python3 tools/stress_route.py LANES.", file=file)
    print("# Format: name x y z heading pitch seconds", file=file)
    print("area citysweep", file=file)
    print("player", *(f"{value:.5f}" for value in player), file=file)
    print("# warmup: moving lead-in from the spawn point", file=file)
    markers = {measured: "measured", cooldown: "cooldown"}
    for i, pose in enumerate(poses):
        name = markers.get(i, f"p{i}")
        print(name, *(f"{value:.5f}" for value in pose),
              f"{POSE_STEP_S if i else 0:g}", file=file)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lanes", type=Path, help="local directed vehicle lane graph JSON")
    args = parser.parse_args()
    try:
        points = route_points(*lane_graph(json.loads(args.lanes.read_text())), CONTROL_POINTS)
        spawn, poses = camera_poses(points, SMOOTHING_M, CORNER_ACCEL_MPS2, CRUISE_MPS)
        write_route(sys.stdout, spawn, poses)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f"stress_route: {error}\n")


if __name__ == "__main__":
    main()
