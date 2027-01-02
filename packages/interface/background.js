// Page sans écran que l'app Android ouvre pour recevoir les fiches, app fermée.
import { android, receiveInBackground } from './phone.js';

android.received(await receiveInBackground());
