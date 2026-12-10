// Topic 5 Main Code
let mut target_linked_list: LinkedTargetList<Target> = LinkedTargetList::new();
    target_linked_list.add(Target { id: 1348 } );
    target_linked_list.add(Target { id: 1104 } );
    target_linked_list.add(Target { id: 1108 } );
    let shared_target_linked_list = Arc::new(Mutex::new(target_linked_list));
    
    let mut handles = vec![];
    let mut rng = rand::rng();

    for handle_index in 0..5 {
        let random_sleep_duration_seconds = rng.random_range(0..5);
        let random_sleep_duration = Duration::from_secs(random_sleep_duration_seconds);

        let target_linked_list = Arc::clone(&shared_target_linked_list);
        let handle = thread::spawn(move || {
            // each thread sleeps for random number of seconds between 0 to 5     
            thread::sleep(random_sleep_duration);
        
            let mut target_ll = target_linked_list.lock().unwrap();
            target_ll.add(Target {id: handle_index});
        });
        handles.push(handle);
    }
    
    for handle in handles {
        handle.join().unwrap();
    }

    println!("{:#?}", shared_target_linked_list);

// Topic 4 main() code:

// let mut target_linked_list: LinkedTargetList<Target> = LinkedTargetList::new();
// 
// target_linked_list.add(Target { id: 1348 } );
// target_linked_list.add(Target { id: 1104 } );
// target_linked_list.add(Target { id: 1108 } );
// 
// println!("{:#?}", target_linked_list);

// Topic 3 main() code:

// let mut attacker_1_state = generate_random_initial_state();
// let mut attacker_2_state = generate_random_initial_state();
// 
// let faction_1: Faction;
// let faction_2: Faction;
// let mut attacker_1 = Attacker::create_attacker_with_state(&mut attacker_1_state);
// println!("Attacker 1 Stored Key: {}", attacker_1.get_api_key());
// let mut attacker_2 = Attacker::create_attacker_with_state(&mut attacker_2_state);
// println!("Attacker 1 Stored Key: {}", attacker_2.get_api_key());
// 
// println!("Attacker 1 status as binary: {:b}", attacker_1.get_state());
// println!("Attacker 2 status as binary: {:b}", attacker_2.get_state());        
//
// println!("Attacker 1 status as u128: {attacker_1:?}");
// println!("Attacker 2 status as u128: {attacker_2:?}");
// 
// println!("Attacker 1 Attacks: {}", attacker_1.get_attacks());
// println!("Attacker 2 Attacks: {}", attacker_2.get_attacks());
// 
// faction_1 = Faction::create_faction_shell_with_attacker(&mut attacker_1);
// faction_2 = Faction::create_faction_shell_with_attacker(&mut attacker_2);
// 
// println!("Does Faction_1 have more attacks than Faction_2? {}", faction_1.has_more_attacks_than(&faction_2));