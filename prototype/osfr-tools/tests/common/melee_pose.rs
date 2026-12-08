/// The position and horizontal facing actually sent to the client in movement 125.
pub fn pose(packet: &[u8]) -> Option<(u64, [f32; 3], [f32; 3])> {
    if !packet.starts_with(&[125, 0]) { return None; }
    let vector = |at: usize| std::array::from_fn(|i| {
        let n = at + i * 4;
        f32::from_le_bytes(packet[n..n + 4].try_into().unwrap())
    });
    Some((u64::from_le_bytes(packet[2..10].try_into().unwrap()), vector(10), vector(22)))
}

pub fn assert_facing(at: [f32; 3], face: [f32; 3], target: [f32; 3]) {
    let (x, z) = (target[0] - at[0], target[2] - at[2]);
    let cosine = (x * face[0] + z * face[2]) / (x.hypot(z) * face[0].hypot(face[2]));
    assert!(cosine > 0.995, "actor {at:?} looks {face:?}, not toward {target:?}");
}

/// Three bodies do not surround the target if they all fit within one semicircle.
pub fn assert_surround(positions: [[f32; 3]; 3], target: [f32; 3]) {
    let mut angles = positions.map(|p| (p[2] - target[2]).atan2(p[0] - target[0]));
    angles.sort_by(f32::total_cmp);
    let largest = (angles[1] - angles[0]).max(angles[2] - angles[1])
        .max(std::f32::consts::TAU + angles[0] - angles[2]);
    assert!(largest < std::f32::consts::PI, "one-sided formation: {angles:?} about {target:?}");
}
