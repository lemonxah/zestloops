const HEADER: usize = 48;

pub fn pack(class: &str, state: &[u8]) -> Option<Vec<u8>> {
    let length = u32::from_le_bytes(state.get(..4)?.try_into().ok()?) as usize;
    let component = state.get(4..4usize.checked_add(length)?)?;
    let controller = &state[4 + length..];
    if class.len() != 32 {
        return None;
    }
    let list = (HEADER + component.len() + controller.len()) as i64;
    let mut out = Vec::with_capacity(list as usize + 64);
    out.extend_from_slice(b"VST3");
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(class.as_bytes());
    out.extend_from_slice(&list.to_le_bytes());
    out.extend_from_slice(component);
    out.extend_from_slice(controller);
    out.extend_from_slice(b"List");
    out.extend_from_slice(&2i32.to_le_bytes());
    let parts = [(b"Comp", HEADER, component.len()), (b"Cont", HEADER + component.len(), controller.len())];
    for (name, at, size) in parts {
        out.extend_from_slice(name);
        out.extend_from_slice(&(at as i64).to_le_bytes());
        out.extend_from_slice(&(size as i64).to_le_bytes());
    }
    Some(out)
}

pub fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    if data.get(..4)? != b"VST3" {
        return None;
    }
    let long = |at: usize| Some(u64::from_le_bytes(data.get(at..at.checked_add(8)?)?.try_into().ok()?) as usize);
    let list = long(40)?;
    if data.get(list..list.checked_add(4)?)? != b"List" {
        return None;
    }
    let count = u32::from_le_bytes(data.get(list + 4..list + 8)?.try_into().ok()?);
    let (mut component, mut controller): (&[u8], &[u8]) = (&[], &[]);
    for entry in 0..count.min(64) as usize {
        let at = list + 8 + entry * 20;
        let (from, size) = (long(at + 4)?, long(at + 12)?);
        let part = data.get(from..from.checked_add(size)?)?;
        match data.get(at..at + 4)? {
            b"Comp" => component = part,
            b"Cont" => controller = part,
            _ => {}
        }
    }
    let mut out = (component.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(component);
    out.extend_from_slice(controller);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_survives_the_preset_file() {
        let state = [&3u32.to_le_bytes()[..], &[1, 2, 3, 9, 8]].concat();
        let class = "D39D5B69D6AF42FA1234567868495645";
        let file = pack(class, &state).unwrap();
        assert_eq!(&file[8..40], class.as_bytes());
        assert_eq!(unpack(&file).unwrap(), state);
        assert!(unpack(&file[..60]).is_none() && unpack(b"CcnK").is_none());
        assert!(pack("short", &state).is_none() && pack(class, &[9, 0, 0, 0, 1]).is_none());
    }
}
